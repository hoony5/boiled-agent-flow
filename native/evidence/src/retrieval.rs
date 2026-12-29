use crate::{common::*, store};
use regex::Regex;
use rusqlite::{params_from_iter, Connection, Row};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::LazyLock,
};
static TERM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)[a-z][a-z0-9_-]*|[가-힣]{2,}").unwrap());
pub fn terms(query: &str, aliases: &[String], stop: &[String]) -> Result<Vec<String>> {
    require(
        !query.is_empty() && query.chars().count() <= 3000,
        "evidence_rag_query_missing_or_too_large",
    )?;
    let ignored: BTreeSet<_> = stop.iter().map(|word| word.trim().to_lowercase()).collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for word in TERM
        .find_iter(query)
        .map(|m| m.as_str())
        .chain(aliases.iter().map(String::as_str))
    {
        let word = word.trim().to_lowercase();
        if (2..=40).contains(&word.chars().count())
            && !word.contains('\0')
            && !ignored.contains(&word)
            && seen.insert(word.clone())
        {
            out.push(word);
            if out.len() == 32 {
                break;
            }
        }
    }
    Ok(out)
}
fn boundary(c: Option<char>) -> bool {
    c.is_none_or(|x| !x.is_ascii_lowercase() && !x.is_ascii_digit())
}
pub fn word_present(term: &str, content: &str) -> bool {
    if term.is_empty() {
        return false;
    }
    let mut start = 0;
    while let Some(found) = content[start..].find(term) {
        let i = start + found;
        if boundary(content[..i].chars().next_back())
            && boundary(content[i + term.len()..].chars().next())
        {
            return true;
        }
        start = i + content[i..].chars().next().unwrap().len_utf8();
    }
    false
}
pub fn weighted(term: &str, title: &str, description: &str, content: &str) -> u64 {
    if word_present(term, title) {
        6
    } else if word_present(term, description) {
        3
    } else if word_present(term, content) {
        1
    } else {
        0
    }
}
pub fn matched(hit: &Value, tokens: &[String]) -> Result<Vec<String>> {
    let headings: Vec<String> = decode(hit["heading_path"].clone())?;
    let corpus = format!(
        "{} {} {} {}",
        fields(hit, "content")?,
        fields(hit, "description")?,
        fields(hit, "skill_name")?,
        headings.join(" ")
    )
    .to_lowercase();
    Ok(tokens
        .iter()
        .filter(|t| word_present(t, &corpus))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect())
}
#[cfg(test)]
fn rank(hit: &mut Value, tokens: &[String]) -> Result<()> {
    rank_with(hit, &Scorer::new(tokens))
}
#[cfg(test)]
fn rank_with(hit: &mut Value, scorer: &Scorer<'_>) -> Result<()> {
    let headings: Vec<String> = decode(hit["heading_path"].clone())?;
    let title = format!("{} {}", fields(hit, "skill_name")?, headings.join(" ")).to_lowercase();
    let desc = fields(hit, "description")?.to_lowercase();
    let content = fields(hit, "content")?.to_lowercase();
    let (terms, score, _) = scorer.score(&title, &desc, &content);
    hit["retrieval_score"] = json!(score);
    hit["matched_terms"] = json!(terms);
    Ok(())
}

// Unique matched terms are sorted; RAG counts each once, whereas skill
// ranking preserves the original score contribution of duplicate tokens.
pub(crate) fn score_fields<'a>(
    title: &str,
    desc: &str,
    content: &str,
    tokens: &'a [String],
) -> (Vec<&'a str>, u64, u64) {
    let corpus = tokens
        .iter()
        .any(|t| t.contains(' '))
        .then(|| format!("{content} {desc} {title}"));
    let mut matches = BTreeMap::new();
    let mut unique = 0;
    let mut repeated = 0;
    for token in tokens {
        if let Some(&weight) = matches.get(token.as_str()) {
            repeated += weight;
            continue;
        }
        let weight = weighted(token, title, desc, content);
        if weight != 0 || corpus.as_ref().is_some_and(|c| word_present(token, c)) {
            matches.insert(token.as_str(), weight);
            unique += weight;
            repeated += weight;
        }
    }
    (matches.into_keys().collect(), unique, repeated)
}

pub(crate) struct Scorer<'a> {
    original: &'a [String],
    terms: Vec<(&'a str, u64)>,
    automaton: Option<aho_corasick::AhoCorasick>,
}
impl<'a> Scorer<'a> {
    pub(crate) fn new(tokens: &'a [String]) -> Self {
        // Fixed-width masks are only an optimization. Keep the old path for
        // host-owned unbounded inputs and unusually large pattern sets.
        if tokens.len() > 64 || tokens.iter().map(String::len).sum::<usize>() > 4096 {
            return Self {
                original: tokens,
                terms: vec![],
                automaton: None,
            };
        }
        let mut terms = BTreeMap::new();
        for token in tokens.iter().filter(|t| !t.is_empty()) {
            *terms.entry(token.as_str()).or_insert(0) += 1;
        }
        let terms: Vec<_> = terms.into_iter().collect();
        let automaton = (terms.len() >= 8)
            .then(|| aho_corasick::AhoCorasick::new(terms.iter().map(|(term, _)| *term)).ok())
            .flatten();
        Self {
            original: tokens,
            terms,
            automaton,
        }
    }

    fn scan(&self, field: &str, mut missing: u64) -> u64 {
        if missing == 0 {
            return 0;
        }
        let requested = missing;
        if let Some(automaton) = self
            .automaton
            .as_ref()
            .filter(|_| missing.count_ones() >= 4 && field.len() >= 128)
        {
            let bytes = field.as_bytes();
            let boundary_byte =
                |b: Option<&u8>| b.is_none_or(|b| !b.is_ascii_lowercase() && !b.is_ascii_digit());
            // Repetitive text can produce many overlapping occurrences.
            // Bound that work, then use exact single-pattern lookup for the
            // unresolved terms. UTF-8 pattern edges are character edges.
            for (n, found) in automaton.find_overlapping_iter(field).enumerate() {
                if n >= 256 {
                    return (requested & !missing) | self.scan_exact(field, missing);
                }
                let bit = 1u64 << found.pattern().as_usize();
                if missing & bit != 0
                    && boundary_byte(found.start().checked_sub(1).and_then(|i| bytes.get(i)))
                    && boundary_byte(bytes.get(found.end()))
                {
                    missing &= !bit;
                    if missing == 0 {
                        return requested;
                    }
                }
            }
            return requested & !missing;
        }
        self.scan_exact(field, requested)
    }

    fn scan_exact(&self, field: &str, mut missing: u64) -> u64 {
        let mut matched = 0;
        while missing != 0 {
            let i = missing.trailing_zeros() as usize;
            let bit = 1u64 << i;
            missing &= !bit;
            if word_present(self.terms[i].0, field) {
                matched |= bit;
            }
        }
        matched
    }

    pub(crate) fn score(&self, title: &str, desc: &str, content: &str) -> (Vec<&'a str>, u64, u64) {
        if self.terms.is_empty() {
            return score_fields(title, desc, content, self.original);
        }
        let all = u64::MAX >> (64 - self.terms.len());
        let title_bits = self.scan(title, all);
        let desc_bits = self.scan(desc, all & !title_bits);
        let body_bits = self.scan(content, all & !(title_bits | desc_bits));
        let weighted_bits = title_bits | desc_bits | body_bits;
        let remaining_aliases = self
            .terms
            .iter()
            .enumerate()
            .fold(0u64, |bits, (i, (term, _))| {
                let bit = 1u64 << i;
                if weighted_bits & bit == 0 && term.contains(' ') {
                    bits | bit
                } else {
                    bits
                }
            });
        // An alias may cross one of the ASCII-space field separators.
        // Such matches retain their historical zero weight.
        let cross = if remaining_aliases != 0 {
            self.scan(&format!("{content} {desc} {title}"), remaining_aliases)
        } else {
            0
        };
        let mut matched = Vec::with_capacity((weighted_bits | cross).count_ones() as usize);
        let mut unique = 0;
        let mut repeated = 0;
        for (i, (term, count)) in self.terms.iter().enumerate() {
            let bit = 1u64 << i;
            if (weighted_bits | cross) & bit == 0 {
                continue;
            }
            let weight = if title_bits & bit != 0 {
                6
            } else if desc_bits & bit != 0 {
                3
            } else if body_bits & bit != 0 {
                1
            } else {
                0
            };
            matched.push(*term);
            unique += weight;
            repeated += weight * count;
        }
        (matched, unique, repeated)
    }
}

#[cfg(test)]
mod rank_tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn planned_scoring_preserves_exact_boundaries_and_duplicate_weights(
            tokens in prop::collection::vec(
                prop::sample::select(vec!["", "a", "aa", "ab", "a a", "a\tb", "한글", "검증", "σ", "ς", "i\u{307}", "Rust", "rust", "-", "a-b", " ", "\0", "42", "1", "🧪", "recovery", "snapshot"]),
                0..65),
            fields in prop::collection::vec(
                prop::sample::select(vec!["a", "aa", "ab", "A", "한글", "검증", "Σ", "σ", "ς", "i\u{307}", "Rust", "rust", "-", "a-b", " ", "\0", "42", "1", "🧪", "recovery", "snapshot", "\t"]),
                0..400),
        ) {
            let field = |offset| fields.iter().skip(offset).step_by(3).copied().collect::<String>();
            let tokens:Vec<_> = tokens.into_iter().map(str::to_owned).collect();
            let (title,desc,content)=(field(0),field(1),field(2));
            prop_assert_eq!(Scorer::new(&tokens).score(&title,&desc,&content),score_fields(&title,&desc,&content,&tokens));
        }
    }

    #[test]
    fn overlapping_and_bounded_match_fallback_preserve_results() {
        let tokens: Vec<_> = [
            "a", "aa", "aaa", "aaaa", "a a", "z", "az", "b", "bb", "a b", "a b", "한글", "🧪",
            "missing",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let scorer = Scorer::new(&tokens);
        assert!(scorer.automaton.is_some());
        for text in [
            "aaaa".repeat(2000) + " a b 한글 🧪 z",
            "a aa aaa aaaa ".repeat(2000) + " az b bb",
            "한글🧪aaaa".repeat(2000) + " a a",
        ] {
            assert_eq!(
                scorer.score("aa", "a", &text),
                score_fields("aa", "a", &text, &tokens)
            );
        }
    }

    #[test]
    #[ignore = "manual paired lexical score benchmark"]
    fn planned_score_comparison() {
        use std::{hint::black_box, time::Instant};
        fn stats(mut xs: Vec<f64>) -> Value {
            xs.sort_by(f64::total_cmp);
            json!({"p50_ms":xs[xs.len()/2],"p95_ms":xs[(xs.len()*95).div_ceil(100)-1],"samples_ms":xs})
        }
        let tokens: Vec<_> = [
            "rust",
            "transaction",
            "rollback",
            "snapshot",
            "verify",
            "evidence",
            "recovery",
            "validation",
            "artifact",
            "integrity",
            "constraint",
            "precondition",
            "nonexistent",
            "verify transaction",
            "verify",
            "mutex",
            "thread",
            "memory",
            "allocation",
            "reference",
            "network",
            "state",
            "session",
            "atomic",
            "concurrency",
            "error",
            "result",
            "database",
            "query",
            "timeout",
            "guard",
            "worker",
            "agent",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let mut cases = Vec::new();
        for n in [3, 15, 33] {
            for (name, content) in [
                (
                    "short",
                    "verify transaction rollback and preserve recovery evidence.".to_owned(),
                ),
                (
                    "repetitive",
                    "review the operational record and validate each artifact. ".repeat(32),
                ),
                (
                    "sparse",
                    ("the quick brown fox jumps over a lazy dog. ".repeat(256))
                        + " snapshot verify",
                ),
                ("dense", tokens.join(" ").repeat(96)),
            ] {
                let ts = &tokens[..n];
                let scorer = Scorer::new(ts);
                let (title, desc) = (
                    "storage rust recovery snapshot",
                    "rust transaction recovery",
                );
                let expected = score_fields(title, desc, &content, ts);
                assert_eq!(scorer.score(title, desc, &content), expected);
                let mut samples = [vec![], vec![]];
                for i in 0..23 {
                    for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                        let t = Instant::now();
                        for _ in 0..512 {
                            let result = if arm == 0 {
                                score_fields(
                                    black_box(title),
                                    black_box(desc),
                                    black_box(&content),
                                    black_box(ts),
                                )
                            } else {
                                scorer.score(black_box(title), black_box(desc), black_box(&content))
                            };
                            black_box(result);
                        }
                        let ms = t.elapsed().as_secs_f64() * 1000.0;
                        if i >= 2 {
                            samples[arm].push(ms);
                        }
                    }
                }
                let [before, after] = samples;
                cases.push(json!({"tokens":n,"case":name,"content_bytes":content.len(),"hits":512,"before":stats(before),"after":stats(after)}));
            }
        }
        println!(
            "PLANNED_SCORE={}",
            json!({"pairs":21,"warmups":2,"setup_excluded":true,"cases":cases})
        );
    }

    #[test]
    fn cross_field_alias_keeps_legacy_zero_weight_match() {
        let mut hit = json!({"content":"verify","description":"snapshot","skill_name":"storage","heading_path":["rollback"]});
        rank(
            &mut hit,
            &[
                "verify snapshot".into(),
                "storage rollback".into(),
                "verify".into(),
            ],
        )
        .unwrap();
        assert_eq!(
            hit["matched_terms"],
            json!(["storage rollback", "verify", "verify snapshot"])
        );
        assert_eq!(hit["retrieval_score"], 7);
    }

    proptest! {
        #[test]
        fn ranking_matches_legacy_normalization_and_weights(
            pieces in prop::collection::vec(prop::sample::select(vec!["A", "a", "aa", "한글", "검증", "Σ", "ΟΣ", "ς", "İ", "\u{301}", " ", "-", "\t"]), 4..80),
            terms in prop::collection::vec(prop::sample::select(vec!["a", "aa", "한글", "검증", "σ", "ς", "ος", "i\u{307}", "a a", "한글 검증", " ", "aa 한글", "", "a\t"]), 0..40)
        ) {
            let field = |offset| pieces.iter().skip(offset).step_by(4).copied().collect::<String>();
            let mut hit = json!({"content":field(0),"description":field(1),"skill_name":field(2),"heading_path":[field(3)]});
            let tokens:Vec<String> = terms.into_iter().map(str::to_owned).collect();
            let expected = matched(&hit,&tokens).unwrap();
            let title = format!("{} {}",hit["skill_name"].as_str().unwrap(),hit["heading_path"][0].as_str().unwrap()).to_lowercase();
            let desc = hit["description"].as_str().unwrap().to_lowercase();
            let content = hit["content"].as_str().unwrap().to_lowercase();
            let score:u64 = expected.iter().map(|t| weighted(t,&title,&desc,&content)).sum();
            let (actual, unique, repeated) = score_fields(&title, &desc, &content, &tokens);
            prop_assert_eq!(actual, expected.iter().map(String::as_str).collect::<Vec<_>>());
            prop_assert_eq!(unique, score);
            prop_assert_eq!(repeated, tokens.iter().map(|t| weighted(t,&title,&desc,&content)).sum::<u64>());
            rank(&mut hit,&tokens).unwrap();
            prop_assert_eq!(&hit["matched_terms"],&json!(expected));
            prop_assert_eq!(&hit["retrieval_score"],&json!(score));
        }
    }
}
pub fn diversity(hits: &[Value], score_key: &str, owner_key: &str) -> Result<Vec<usize>> {
    if hits.is_empty() {
        return Ok(vec![]);
    }
    let scores: Vec<_> = hits
        .iter()
        .map(|h| {
            h[score_key]
                .as_f64()
                .filter(|s| s.is_finite())
                .ok_or("invalid_retrieval_score".to_owned())
        })
        .collect::<Result<_>>()?;
    diversity_order(&scores, |i| fields(&hits[i], owner_key))
}
fn diversity_order<'a>(
    scores: &[f64],
    owner: impl Fn(usize) -> Result<&'a str>,
) -> Result<Vec<usize>> {
    let best = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut lookup = BTreeMap::new();
    let mut order = Vec::new();
    for (i, score) in scores.iter().enumerate() {
        if *score < 5f64.max(best * 0.68) {
            continue;
        }
        let owner = owner(i)?;
        let next_group = lookup.len();
        let (group, depth) = lookup.entry(owner).or_insert((next_group, 0usize));
        order.push((*depth, *group, i));
        *depth += 1;
    }
    // Exact legacy layer/score ordering with first-seen owner tie-break,
    // without visiting every exhausted group once per remaining layer.
    order.sort_unstable_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| scores[b.2].total_cmp(&scores[a.2]))
            .then_with(|| a.1.cmp(&b.1))
    });
    Ok(order.into_iter().map(|(_, _, index)| index).collect())
}
const COLUMNS:&str="c.chunk_id,c.source_id,c.heading_path_json,c.start_line,c.end_line,c.start_char,c.end_char,c.start_byte,c.end_byte,c.content_sha256,c.content,c.facets_json,s.skill_name,s.source_path,s.source_sha256,s.kind,s.description";
// The writer emits a compact, deterministic typed facet encoding.
// Validate that exact encoding before using the compact representation;
// otherwise retain the complete legacy dynamic JSON value. This preserves
// arbitrary host-owned/older index fields, number spelling and errors.
enum SqlFacets {
    Typed(crate::markdown::Facets),
    Dynamic(Value),
}
impl SqlFacets {
    fn parse(raw: &str) -> Result<Self> {
        if let Ok(typed) = serde_json::from_str::<crate::markdown::Facets>(raw) {
            // Compare the typed serialization without allocating a second
            // encoded string. Whitespace, unknown fields, duplicate keys,
            // unusual numbers and other noncanonical shapes use Value.
            struct Exact<'a>(&'a [u8]);
            impl std::io::Write for Exact<'_> {
                fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                    let Some(rest) = self.0.strip_prefix(bytes) else {
                        return Err(std::io::Error::other("noncanonical facets"));
                    };
                    self.0 = rest;
                    Ok(bytes.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            let mut exact = Exact(raw.as_bytes());
            if serde_json::to_writer(&mut exact, &typed).is_ok() && exact.0.is_empty() {
                return Ok(Self::Typed(typed));
            }
        }
        serde_json::from_str(raw)
            .map(Self::Dynamic)
            .map_err(|_| "invalid_index_json".into())
    }
    fn needs_guard(&self) -> bool {
        match self {
            Self::Typed(v) => {
                (v.contains_key("procedure") || v.contains_key("tool_command"))
                    && !v.contains_key("constraint")
                    && !v.contains_key("precondition")
            }
            Self::Dynamic(v) => needs_guard(v),
        }
    }
    fn into_value(self) -> Value {
        match self {
            Self::Typed(v) => crate::markdown::wire_facets(v),
            Self::Dynamic(v) => v,
        }
    }
}
// SQL-native representation. JSON-valued fields intentionally retain
// their legacy shape validation timing; SQL decoding does not reject
// a malformed heading/facet solely because it is not a typed array/map.
struct SqlHit {
    chunk_id: String,
    source_id: i64,
    heading_path: Value,
    start_line: i64,
    end_line: i64,
    start_char: i64,
    end_char: i64,
    start_byte: i64,
    end_byte: i64,
    content_sha256: String,
    content: String,
    facets: SqlFacets,
    skill_name: String,
    source_path: String,
    source_sha256: String,
    kind: String,
    description: String,
    fts_rank: f64,
}
impl SqlHit {
    fn read(row: &Row<'_>) -> Result<Self> {
        let text = |i| -> Result<String> { sql(row.get(i)) };
        let number = |i| -> Result<i64> { sql(row.get(i)) };
        let parse = |i| -> Result<Value> {
            let raw = sql(row.get_ref(i))?;
            match raw.as_str() {
                Ok(raw) => serde_json::from_str(raw).map_err(|_| "invalid_index_json".into()),
                Err(_) => serde_json::from_str(&text(i)?).map_err(|_| "invalid_index_json".into()),
            }
        };
        let rank: f64 = sql(row.get(17))?;
        require(rank.is_finite(), "invalid_index_rank")?;
        Ok(Self {
            chunk_id: text(0)?,
            source_id: number(1)?,
            heading_path: parse(2)?,
            start_line: number(3)?,
            end_line: number(4)?,
            start_char: number(5)?,
            end_char: number(6)?,
            start_byte: number(7)?,
            end_byte: number(8)?,
            content_sha256: text(9)?,
            content: text(10)?,
            facets: {
                let raw = sql(row.get_ref(11))?;
                match raw.as_str() {
                    Ok(raw) => SqlFacets::parse(raw)?,
                    Err(_) => SqlFacets::parse(&text(11)?)?,
                }
            },
            skill_name: text(12)?,
            source_path: text(13)?,
            source_sha256: text(14)?,
            kind: text(15)?,
            description: text(16)?,
            fts_rank: rank,
        })
    }
    fn into_value(self) -> Value {
        Value::Object(
            [
                ("chunk_id", Value::from(self.chunk_id)),
                ("source_id", Value::from(self.source_id)),
                ("heading_path", self.heading_path),
                ("start_line", Value::from(self.start_line)),
                ("end_line", Value::from(self.end_line)),
                ("start_char", Value::from(self.start_char)),
                ("end_char", Value::from(self.end_char)),
                ("start_byte", Value::from(self.start_byte)),
                ("end_byte", Value::from(self.end_byte)),
                ("content_sha256", Value::from(self.content_sha256)),
                ("content", Value::from(self.content)),
                ("facets", self.facets.into_value()),
                ("skill_name", Value::from(self.skill_name)),
                ("source_path", Value::from(self.source_path)),
                ("source_sha256", Value::from(self.source_sha256)),
                ("kind", Value::from(self.kind)),
                ("description", Value::from(self.description)),
                ("fts_rank", Value::from(self.fts_rank)),
            ]
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
        )
    }
    fn rank<'a>(self, scorer: &Scorer<'a>) -> Result<RankedSql<'a>> {
        let title = normalized_title(&self.skill_name, &self.heading_path)?;
        let desc = lower(&self.description);
        let content = lower(&self.content);
        let (terms, score, _) = scorer.score(&title, &desc, &content);
        Ok(RankedSql {
            row: self,
            score,
            terms,
        })
    }
}
fn lower(text: &str) -> std::borrow::Cow<'_, str> {
    if text.is_ascii() && !text.bytes().any(|b| b.is_ascii_uppercase()) {
        std::borrow::Cow::Borrowed(text)
    } else {
        std::borrow::Cow::Owned(text.to_lowercase())
    }
}
fn normalized_title(name: &str, headings: &Value) -> Result<String> {
    // Preserve the old deserialization error for malformed headings.
    let borrowed = headings
        .as_array()
        .and_then(|xs| xs.iter().map(Value::as_str).collect::<Option<Vec<_>>>());
    let joined = match borrowed {
        Some(xs) => xs.join(" "),
        None => decode::<Vec<String>>(headings.clone())?.join(" "),
    };
    Ok(format!("{name} {joined}").to_lowercase())
}
struct RankedSql<'a> {
    row: SqlHit,
    score: u64,
    terms: Vec<&'a str>,
}
impl RankedSql<'_> {
    fn into_value(self) -> Value {
        let mut hit = self.row.into_value();
        hit["retrieval_score"] = json!(self.score);
        hit["matched_terms"] = json!(self.terms);
        hit
    }
}
fn unpack(row: &Row<'_>) -> Result<Value> {
    Ok(SqlHit::read(row)?.into_value())
}
fn unique(xs: &[String]) -> Vec<&str> {
    let mut seen = BTreeSet::new();
    xs.iter()
        .map(String::as_str)
        .filter(|x| seen.insert(*x))
        .collect()
}
fn placeholders(n: usize) -> String {
    vec!["?"; n].join(",")
}
fn filters<'a>(
    owners: &'a [String],
    dimensions: &'a [String],
    limit: usize,
) -> Result<(Vec<&'a str>, Vec<&'a str>)> {
    let owners = unique(owners);
    let dims = unique(dimensions);
    require(
        owners.len() <= 2000 && dims.len() <= 48 && (1..=2000).contains(&limit),
        "evidence_rag_fts_budget_invalid",
    )?;
    require(
        owners.iter().chain(&dims).all(|s| !s.is_empty()),
        "evidence_rag_fts_filter_invalid",
    )?;
    Ok((owners, dims))
}
/// Read-only ranked candidates for a host with an explicit custom ranking policy.
pub fn candidates(
    conn: &Connection,
    tokens: &[String],
    owners: &[String],
    dimensions: &[String],
    limit: usize,
) -> Result<Vec<Value>> {
    Ok(sql_candidates(conn, tokens, owners, dimensions, limit)?
        .into_iter()
        .map(SqlHit::into_value)
        .collect())
}

fn sql_candidates(
    conn: &Connection,
    tokens: &[String],
    owners: &[String],
    dimensions: &[String],
    limit: usize,
) -> Result<Vec<SqlHit>> {
    let (owners, dims) = filters(owners, dimensions, limit)?;
    if tokens.is_empty() {
        return Ok(vec![]);
    }
    let format = store::candidate_format(conn)?;
    let join = match format {
        store::Format::V1 => "c.chunk_id=chunk_fts.chunk_id",
        store::Format::V2 => "c.chunk_row=chunk_fts.rowid",
    };
    let mut q=format!("SELECT {COLUMNS},bm25(chunk_fts,0,3,2,2,1,1) AS rank FROM chunk_fts JOIN source_chunks c ON {join} JOIN source_documents s ON s.id=c.source_id WHERE chunk_fts MATCH ? ");
    if !dims.is_empty() {
        q+=&format!("AND EXISTS (SELECT 1 FROM chunk_facets f WHERE f.chunk_id=c.chunk_id AND f.dimension IN ({})) ",placeholders(dims.len()));
    }
    if !owners.is_empty() {
        q += &format!("AND s.skill_name IN ({}) ", placeholders(owners.len()));
    }
    q += match format {
        store::Format::V1 => "ORDER BY rank LIMIT ?",
        store::Format::V2 => "ORDER BY rank,chunk_fts.rowid LIMIT ?",
    };
    let match_query = tokens
        .iter()
        .map(|t| format!("\"{}\"", t.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" OR ");
    let mut params = vec![rusqlite::types::Value::Text(match_query)];
    params.extend(
        dims.into_iter()
            .chain(owners)
            .map(|s| rusqlite::types::Value::Text(s.into())),
    );
    params.push(rusqlite::types::Value::Integer(limit as i64));
    let mut stmt = sql(conn.prepare_cached(&q))?;
    let mut rows = sql(stmt.query(params_from_iter(params)))?;
    let mut out = Vec::new();
    while let Some(r) = sql(rows.next())? {
        out.push(SqlHit::read(r)?);
    }
    Ok(out)
}
pub fn nearest_guard(conn: &Connection, hit: &Value) -> Result<Option<Value>> {
    nearest_guard_for(conn, HitView::Json(hit))
}
fn nearest_guard_for(conn: &Connection, hit: HitView<'_>) -> Result<Option<Value>> {
    let q=format!("SELECT {COLUMNS},0.0 FROM source_chunks c JOIN source_documents s ON s.id=c.source_id WHERE c.source_id=? AND c.chunk_id<>? AND EXISTS (SELECT 1 FROM chunk_facets f WHERE f.chunk_id=c.chunk_id AND f.dimension IN ('constraint','precondition')) ORDER BY abs(c.start_line-?) LIMIT 1");
    let mut stmt = sql(conn.prepare_cached(&q))?;
    let mut rows = sql(stmt.query(rusqlite::params![
        hit.source_id(),
        hit.id()?,
        hit.start_line()
    ]))?;
    if let Some(row) = sql(rows.next())? {
        let mut h = unpack(row)?;
        h["retrieval_score"] = json!(0);
        h["selection_reason"] = json!("same_source_guard");
        Ok(Some(h))
    } else {
        Ok(None)
    }
}

#[derive(Clone, Copy)]
enum HitView<'a> {
    Json(&'a Value),
    Sql(&'a SqlHit),
}
impl<'a> HitView<'a> {
    fn id(self) -> Result<&'a str> {
        match self {
            Self::Json(v) => fields(v, "chunk_id"),
            Self::Sql(v) => Ok(&v.chunk_id),
        }
    }
    fn source_id(self) -> Option<i64> {
        match self {
            Self::Json(v) => v["source_id"].as_i64(),
            Self::Sql(v) => Some(v.source_id),
        }
    }
    fn start_line(self) -> Option<i64> {
        match self {
            Self::Json(v) => v["start_line"].as_i64(),
            Self::Sql(v) => Some(v.start_line),
        }
    }
    fn needs_guard(self) -> bool {
        match self {
            Self::Json(v) => needs_guard(&v["facets"]),
            Self::Sql(v) => v.facets.needs_guard(),
        }
    }
    fn content(self) -> Result<&'a str> {
        match self {
            Self::Json(v) => fields(v, "content"),
            Self::Sql(v) => Ok(&v.content),
        }
    }
    fn source_path(self) -> Result<&'a str> {
        match self {
            Self::Json(v) => fields(v, "source_path"),
            Self::Sql(v) => Ok(&v.source_path),
        }
    }
    fn source_sha(self) -> Result<&'a str> {
        match self {
            Self::Json(v) => fields(v, "source_sha256"),
            Self::Sql(v) => Ok(&v.source_sha256),
        }
    }
    fn content_sha(self) -> Result<&'a str> {
        match self {
            Self::Json(v) => fields(v, "content_sha256"),
            Self::Sql(v) => Ok(&v.content_sha256),
        }
    }
    fn span(self) -> Result<(usize, usize)> {
        let (start, end) = match self {
            Self::Json(v) => (v["start_byte"].as_u64(), v["end_byte"].as_u64()),
            Self::Sql(v) => (
                u64::try_from(v.start_byte).ok(),
                u64::try_from(v.end_byte).ok(),
            ),
        };
        let convert = |n: Option<u64>| {
            n.and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| "skill_rag_chunk_source_mismatch".to_owned())
        };
        Ok((convert(start)?, convert(end)?))
    }
}
trait AssemblyRow {
    fn view(&self) -> HitView<'_>;
    fn into_output(self) -> Value;
}
impl AssemblyRow for Value {
    fn view(&self) -> HitView<'_> {
        HitView::Json(self)
    }
    fn into_output(self) -> Value {
        self
    }
}
impl AssemblyRow for RankedSql<'_> {
    fn view(&self) -> HitView<'_> {
        HitView::Sql(&self.row)
    }
    fn into_output(self) -> Value {
        self.into_value()
    }
}
fn guard_needed(hit: &Value) -> bool {
    needs_guard(&hit["facets"])
}
fn needs_guard(facets: &Value) -> bool {
    (!facets["procedure"].is_null() || !facets["tool_command"].is_null())
        && facets["constraint"].is_null()
        && facets["precondition"].is_null()
}
// Snapshot-local metadata only. The bound applies to retained guard rows,
// not to corpus size; on overflow or malformed metadata use the original SQL.
const GUARD_METADATA_LIMIT: usize = 4096;

struct GuardMeta {
    id: String,
    line: i64,
}

enum GuardRoute {
    Missing,
    Unique(usize),
    Sql,
}

fn guard_route(rows: &[GuardMeta], id: &str, line: Option<i64>) -> GuardRoute {
    let eligible = |&i: &usize| rows[i].id != id;
    let Some(first) = (0..rows.len()).find(eligible) else {
        return GuardRoute::Missing;
    };
    let Some(line) = line else {
        return GuardRoute::Sql;
    };
    let last = (0..rows.len()).rev().find(eligible).unwrap();
    let distance = |i: usize| rows[i].line.checked_sub(line).and_then(i64::checked_abs);
    // SQLite may promote an overflowing subtraction to REAL, and abs(MIN)
    // errors. Checking both eligible extremes proves every intervening
    // subtraction and absolute distance is an exact, representable integer.
    if distance(first).is_none() || distance(last).is_none() {
        return GuardRoute::Sql;
    }
    let split = rows.partition_point(|r| r.line < line);
    // At most two eligible neighbors on either side are needed: the first
    // gives the minimum on that side, the second detects a tied minimum.
    let near = (0..split)
        .rev()
        .filter(eligible)
        .take(2)
        .chain((split..rows.len()).filter(eligible).take(2));
    let mut best = None;
    let mut tied = false;
    for i in near {
        let d = distance(i).unwrap();
        match best {
            None => best = Some((d, i)),
            Some((old, _)) if d < old => {
                best = Some((d, i));
                tied = false;
            }
            Some((old, _)) if d == old => tied = true,
            _ => {}
        }
    }
    if tied {
        // Do not invent a tie-breaker: the existing SQL plan decides.
        GuardRoute::Sql
    } else {
        GuardRoute::Unique(best.unwrap().1)
    }
}

enum GuardState {
    Ready(Value),
    Consumed,
}

enum GuardChoice<'a> {
    Owned(Value),
    Cached(&'a mut GuardState),
}
impl GuardChoice<'_> {
    fn as_ref(&self) -> &Value {
        match self {
            Self::Owned(value) | Self::Cached(GuardState::Ready(value)) => value,
            Self::Cached(GuardState::Consumed) => unreachable!("consumed guard"),
        }
    }
    fn into_owned(self) -> Value {
        match self {
            Self::Owned(value) => value,
            Self::Cached(slot) => match std::mem::replace(slot, GuardState::Consumed) {
                GuardState::Ready(value) => value,
                GuardState::Consumed => unreachable!("consumed guard"),
            },
        }
    }
}

struct GuardIndex {
    rows: BTreeMap<i64, Vec<GuardMeta>>,
    decoded: BTreeMap<(i64, usize), GuardState>,
}
impl GuardIndex {
    fn load(conn: &Connection, rows: &[Value], order: &[usize]) -> Result<Self> {
        let sources: BTreeSet<i64> = order
            .iter()
            .map(|&i| &rows[i])
            .filter(|hit| guard_needed(hit))
            .filter_map(|hit| hit["source_id"].as_i64())
            .collect();
        Self::load_sources(conn, sources)
    }
    fn load_sources(conn: &Connection, sources: BTreeSet<i64>) -> Result<Self> {
        let mut guards = BTreeMap::<i64, Vec<GuardMeta>>::new();
        if !sources.is_empty() {
            // Normal chunk IDs are short; do not retain oversized index
            // fields solely for this optional optimization.
            let q = format!("SELECT c.source_id,CASE WHEN length(CAST(c.chunk_id AS BLOB)) <= 128 THEN c.chunk_id END,c.start_line FROM source_chunks c JOIN source_documents s ON s.id=c.source_id WHERE c.source_id IN ({}) AND EXISTS (SELECT 1 FROM chunk_facets f WHERE f.chunk_id=c.chunk_id AND f.dimension IN ('constraint','precondition')) LIMIT {}", placeholders(sources.len()), GUARD_METADATA_LIMIT + 1);
            let mut stmt = sql(conn.prepare_cached(&q))?;
            let mut found = sql(stmt.query(params_from_iter(sources)))?;
            let mut count = 0;
            while let Some(row) = sql(found.next())? {
                count += 1;
                require(count <= GUARD_METADATA_LIMIT, "rag_guard_metadata_limit")?;
                let source: i64 = sql(row.get(0))?;
                guards.entry(source).or_default().push(GuardMeta {
                    id: sql(row.get(1))?,
                    line: sql(row.get(2))?,
                });
            }
            for source in guards.values_mut() {
                source.sort_unstable_by_key(|row| row.line);
            }
        }
        Ok(Self {
            rows: guards,
            decoded: BTreeMap::new(),
        })
    }

    #[cfg(test)]
    fn nearest<'a>(
        &'a mut self,
        conn: &Connection,
        hit: &Value,
    ) -> Result<Option<GuardChoice<'a>>> {
        self.nearest_for(conn, HitView::Json(hit))
    }
    fn nearest_for<'a>(
        &'a mut self,
        conn: &Connection,
        hit: HitView<'_>,
    ) -> Result<Option<GuardChoice<'a>>> {
        use std::collections::btree_map::Entry;
        let Some(source) = hit.source_id() else {
            return nearest_guard_for(conn, hit).map(|v| v.map(GuardChoice::Owned));
        };
        let id = hit.id()?;
        let Some(rows) = self.rows.get(&source) else {
            return Ok(None);
        };
        let index = match guard_route(rows, id, hit.start_line()) {
            GuardRoute::Missing => return Ok(None),
            GuardRoute::Unique(index) => index,
            GuardRoute::Sql => {
                return nearest_guard_for(conn, hit).map(|v| v.map(GuardChoice::Owned))
            }
        };
        match self.decoded.entry((source, index)) {
            Entry::Vacant(entry) => {
                // The original query still selects and decodes a guard
                // on its first use. Only a matching unique ID is cached.
                let Some(value) = nearest_guard_for(conn, hit)? else {
                    return Ok(None);
                };
                if fields(&value, "chunk_id")? != rows[index].id {
                    return Ok(Some(GuardChoice::Owned(value)));
                }
                Ok(Some(GuardChoice::Cached(
                    entry.insert(GuardState::Ready(value)),
                )))
            }
            Entry::Occupied(entry) => match entry.into_mut() {
                GuardState::Consumed => Ok(None),
                slot => Ok(Some(GuardChoice::Cached(slot))),
            },
        }
    }
}

fn chunk_sha_matches(content: &[u8], pin: &str) -> bool {
    use sha2::{Digest, Sha256};
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let expected = pin.as_bytes();
    if expected.len() != 64 {
        return false;
    }
    Sha256::digest(content)
        .iter()
        .zip(expected.chunks_exact(2))
        .all(|(&b, pair)| pair[0] == HEX[(b >> 4) as usize] && pair[1] == HEX[(b & 15) as usize])
}

// Context has a 36,000-byte budget and a per-row overhead of 250;
// at most 144 verified rows can be retained. A sorted small vector
// preserves Path/str key comparison without allocating a lookup key.
#[derive(Default)]
struct Cache(Vec<(PathBuf, String, Vec<u8>)>);
impl Cache {
    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.len()
    }
    fn new() -> Self {
        Self::default()
    }
    fn source(&mut self, path: &std::path::Path, pin: &str, roots: &Roots) -> Result<&[u8]> {
        match self
            .0
            .binary_search_by(|(p, d, _)| p.as_path().cmp(path).then(d.as_str().cmp(pin)))
        {
            Ok(i) => Ok(&self.0[i].2),
            Err(i) => {
                let raw = source_verified_guarded(path, pin, roots)?;
                self.0.insert(i, (path.to_owned(), pin.to_owned(), raw));
                Ok(&self.0[i].2)
            }
        }
    }
}

fn verify_hit(hit: &Value, roots: &Roots, cache: &mut Cache) -> Result<()> {
    verify_view(HitView::Json(hit), roots, cache)
}
fn verify_view(hit: HitView<'_>, roots: &Roots, cache: &mut Cache) -> Result<()> {
    let path = std::path::Path::new(hit.source_path()?);
    let digest = hit.source_sha()?;
    let raw = cache.source(path, digest, roots)?;
    let (start, end) = hit.span()?;
    let content = raw
        .get(start..end)
        .ok_or("skill_rag_chunk_source_mismatch")?;
    require(
        content == hit.content()?.as_bytes() && {
            let pin = hit.content_sha()?;
            if start == 0 && end == raw.len() {
                // The complete source bytes have already been checked
                // against digest, including on a request-cache hit.
                pin == digest
            } else {
                chunk_sha_matches(content, pin)
            }
        },
        "skill_rag_chunk_source_mismatch",
    )
}
pub fn verify_chunk(hit: &Value, roots: &[PathBuf]) -> Result<Value> {
    verify_hit(hit, &Roots::new(roots)?, &mut Cache::new())?;
    Ok(hit.clone())
}
#[derive(Default, Serialize)]
pub struct Context {
    pub hits: Vec<Value>,
    pub used: usize,
    pub skipped: usize,
}
fn cost<'a>(mut chosen: impl Iterator<Item = &'a Value>) -> Result<usize> {
    chosen.try_fold(0, |a, h| Ok(a + fields(h, "content")?.len() + 250))
}
pub fn assemble(
    conn: &Connection,
    ranked: Vec<Value>,
    budget: usize,
    roots: &[PathBuf],
) -> Result<Context> {
    assemble_inner(conn, ranked, budget, roots, false)
}

fn assemble_inner(
    conn: &Connection,
    mut ranked: Vec<Value>,
    budget: usize,
    roots: &[PathBuf],
    snapshot: bool,
) -> Result<Context> {
    require(
        (1..=36_000).contains(&budget),
        "skill_rag_context_budget_invalid",
    )?;
    let roots = Roots::new(roots)?;
    let order = diversity(&ranked, "retrieval_score", "skill_name")?;
    // If the optimization query fails (e.g. a malformed index), retain the
    // original per-hit query and its failure/validation behavior.
    let guards = if snapshot {
        GuardIndex::load(conn, &ranked, &order).ok()
    } else {
        None
    };
    assemble_ordered(
        conn,
        order.into_iter().map(|i| std::mem::take(&mut ranked[i])),
        budget,
        &roots,
        guards,
    )
}

fn assemble_ordered<T: AssemblyRow>(
    conn: &Connection,
    ranked: impl IntoIterator<Item = T>,
    budget: usize,
    roots: &Roots,
    mut guards: Option<GuardIndex>,
) -> Result<Context> {
    let mut context = Context::default();
    let mut seen = BTreeSet::new();
    let mut cache = Cache::new();
    for hit in ranked {
        let view = hit.view();
        let id = view.id()?;
        if seen.contains(id) {
            continue;
        }
        let guard = if view.needs_guard() {
            let parent = match &mut guards {
                Some(guards) => guards.nearest_for(conn, view)?,
                None => nearest_guard_for(conn, view)?.map(GuardChoice::Owned),
            };
            match parent {
                Some(parent) if seen.contains(fields(parent.as_ref(), "chunk_id")?) => {
                    drop(parent.into_owned());
                    None
                }
                other => other,
            }
        } else {
            None
        };
        // Preserve guard-before-hit cost and verification order. The
        // expensive JSON projection is required only after acceptance.
        let guard_cost = cost(guard.iter().map(|v| v.as_ref()))?;
        let bytes = guard_cost + view.content()?.len() + 250;
        if bytes > budget - context.used {
            context.skipped += 1;
            continue;
        }
        if let Some(parent) = &guard {
            verify_hit(parent.as_ref(), roots, &mut cache)?;
            seen.insert(fields(parent.as_ref(), "chunk_id")?.to_owned());
        }
        verify_view(view, roots, &mut cache)?;
        seen.insert(id.to_owned());
        context.used += bytes;
        if let Some(parent) = guard {
            context.hits.push(parent.into_owned());
        }
        context.hits.push(hit.into_output());
    }
    Ok(context)
}
fn default_budget() -> usize {
    16_000
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Search {
    pub db: PathBuf,
    pub question: String,
    #[serde(default)]
    pub roots: Vec<PathBuf>,
    #[serde(default)]
    pub owners: Vec<String>,
    #[serde(default)]
    pub dimensions: Vec<String>,
    #[serde(default = "default_budget")]
    pub budget_bytes: usize,
    #[serde(default)]
    pub ignored_terms: Vec<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
}
pub fn search(args: Search) -> Result<Value> {
    require(
        (1..=36_000).contains(&args.budget_bytes),
        "skill_rag_context_budget_invalid",
    )?;
    let tokens = terms(&args.question, &args.aliases, &args.ignored_terms)?;
    if tokens.is_empty() {
        filters(&args.owners, &args.dimensions, 256)?;
        return Ok(result(&args, Context::default(), 0));
    }
    let mut conn = store::open(&args.db)?;
    // A single read snapshot avoids acquiring and releasing a SQLite read
    // transaction for every guard query. Keep caller-owned assemble() unchanged.
    let tx = sql(conn.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred))?;
    let rows = sql_candidates(&tx, &tokens, &args.owners, &args.dimensions, 256)?;
    let scorer = Scorer::new(&tokens);
    let mut rows: Vec<_> = rows
        .into_iter()
        .map(|row| row.rank(&scorer))
        .collect::<Result<_>>()?;
    rows.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(a.row.chunk_id.cmp(&b.row.chunk_id))
    });
    let count = rows.len();
    let state = assemble_sql(&tx, rows, args.budget_bytes, &args.roots)?;
    sql(tx.commit())?;
    Ok(result(&args, state, count))
}
fn assemble_sql(
    conn: &Connection,
    ranked: Vec<RankedSql<'_>>,
    budget: usize,
    roots: &[PathBuf],
) -> Result<Context> {
    require(
        (1..=36_000).contains(&budget),
        "skill_rag_context_budget_invalid",
    )?;
    let roots = Roots::new(roots)?;
    let scores: Vec<_> = ranked.iter().map(|r| r.score as f64).collect();
    let order = diversity_order(&scores, |i| Ok(ranked[i].row.skill_name.as_str()))?;
    let sources = order
        .iter()
        .map(|&i| &ranked[i].row)
        .filter(|r| r.facets.needs_guard())
        .map(|r| r.source_id)
        .collect();
    let guards = GuardIndex::load_sources(conn, sources).ok();
    let mut rows: Vec<_> = ranked.into_iter().map(Some).collect();
    // Typed candidates cross the JSON boundary only once accepted. The
    // shared borrowed view preserves verification and error order.
    assemble_ordered(
        conn,
        order.into_iter().map(|i| rows[i].take().unwrap()),
        budget,
        &roots,
        guards,
    )
}

#[cfg(test)]
mod typed_retrieval_tests {
    use super::*;
    #[test]
    fn compact_facets_preserve_noncanonical_and_malformed_values() {
        for raw in [
            r#"{"procedure":[{"end_char":2,"start_char":1,"text":"검증"}]}"#,
            r#"{"procedure":[{"end_char":2,"start_char":1,"text":"x","extra":true}]}"#,
            r#"{"procedure":[{"end_char":-0,"start_char":0,"text":"x"}]}"#,
            r#"{"procedure":[{"end_char":2.0,"start_char":1,"text":"x"}]}"#,
            r#"{"procedure":true,"constraint":null}"#,
            r#"{"procedure":[],"constraint":[]}"#,
            r#"{"procedure":null,"procedure":true}"#,
            r#"{"procedure":[{"end_char":18446744073709551616,"start_char":0,"text":"x"}]}"#,
            "{}",
            "[]",
            "null",
            "true",
            "123",
            "\"text\"",
            "{",
        ] {
            let expected =
                serde_json::from_str::<Value>(raw).map_err(|_| "invalid_index_json".to_owned());
            let actual = SqlFacets::parse(raw).map(|v| {
                let guard = v.needs_guard();
                let value = v.into_value();
                assert_eq!(guard, needs_guard(&value), "{raw}");
                value
            });
            assert_eq!(
                actual.as_ref().map(Value::to_string),
                expected.as_ref().map(Value::to_string),
                "{raw}"
            );
        }
        assert!(matches!(
            SqlFacets::parse(r#"{"procedure":[{"end_char":2,"start_char":1,"text":"x"}]}"#)
                .unwrap(),
            SqlFacets::Typed(_)
        ));
    }

    use std::fs;
    fn legacy_search(args: Search) -> Result<Value> {
        require(
            (1..=36_000).contains(&args.budget_bytes),
            "skill_rag_context_budget_invalid",
        )?;
        let tokens = terms(&args.question, &args.aliases, &args.ignored_terms)?;
        if tokens.is_empty() {
            filters(&args.owners, &args.dimensions, 256)?;
            return Ok(result(&args, Context::default(), 0));
        }
        let mut conn = store::open(&args.db)?;
        let tx = sql(conn.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred))?;
        let mut rows = candidates(&tx, &tokens, &args.owners, &args.dimensions, 256)?;
        let scorer = Scorer::new(&tokens);
        for row in &mut rows {
            rank_with(row, &scorer)?;
        }
        rows.sort_by(|a, b| {
            b["retrieval_score"]
                .as_u64()
                .cmp(&a["retrieval_score"].as_u64())
                .then(a["chunk_id"].as_str().cmp(&b["chunk_id"].as_str()))
        });
        let count = rows.len();
        let state = assemble_inner(&tx, rows, args.budget_bytes, &args.roots, true)?;
        sql(tx.commit())?;
        Ok(result(&args, state, count))
    }
    fn fixture(root: &std::path::Path) -> Vec<Value> {
        (0..32)
            .map(|i| {
                let file = root.join(format!("source-{i:03}.md"));
                let mut text = format!("---\nname: fixture-{i}\ndescription: recovery\n---\n");
                for j in 0..16 {
                    let body = match (i + j) % 4 {
                        0 => "Verify transaction rollback and preserve snapshot evidence.",
                        1 => "Run transaction rollback and verify results.",
                        2 => "Do not omit safeguards. 검증 café.",
                        _ => "Unrelated graphics and network procedure.",
                    };
                    text.push_str(&format!("## Section {j}\n{body}\n"));
                }
                fs::write(&file, text).unwrap();
                json!({"name":format!("owner-{}",i%8),"path":file})
            })
            .collect()
    }
    fn request(
        db: &std::path::Path,
        root: &std::path::Path,
        question: &str,
        budget: usize,
        owners: Vec<&str>,
        dimensions: Vec<&str>,
    ) -> Value {
        json!({"db":db,"roots":[root],"question":question,"budget_bytes":budget,"owners":owners,"dimensions":dimensions})
    }
    fn assert_paths(v: Value) {
        let expected = legacy_search(decode(v.clone()).unwrap());
        assert_eq!(search(decode(v).unwrap()), expected);
    }
    #[test]
    fn typed_search_preserves_both_formats_and_context_guards() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("sources");
        fs::create_dir(&root).unwrap();
        let entries = fixture(&root);
        for v2 in [false, true] {
            let db = d.path().join(if v2 { "v2.db" } else { "v1.db" });
            if v2 {
                store::rebuild_v2(&db, decode(json!(entries)).unwrap(), std::slice::from_ref(&root)).unwrap();
            } else {
                store::rebuild(&db, decode(json!(entries)).unwrap(), std::slice::from_ref(&root)).unwrap();
            }
            for (q, owners, dims) in [
                (
                    "verify transaction rollback snapshot recovery evidence",
                    vec![],
                    vec![],
                ),
                ("transaction recovery", vec!["owner-1"], vec![]),
                ("검증 café", vec![], vec!["constraint"]),
                ("graphics", vec![], vec![]),
                ("nonexistent", vec![], vec![]),
                ("!", vec![], vec![]),
            ] {
                for budget in [512, 16000, 36000] {
                    let mut v = request(&db, &root, q, budget, owners.clone(), dims.clone());
                    v["aliases"] = json!(["verify transaction", "rollback snapshot"]);
                    assert_paths(v);
                }
            }
            let v = request(
                &db,
                &root,
                "verify transaction rollback snapshot recovery evidence",
                16000,
                vec![],
                vec![],
            );
            let expected = search(decode(v.clone()).unwrap()).unwrap();
            assert!(expected["selected_chunk_count"].as_u64().unwrap() > 0);
            // Invalid JSON shapes retain the original heading validation.
            let c = Connection::open(&db).unwrap();
            c.execute("UPDATE source_chunks SET heading_path_json='{}'", [])
                .unwrap();
            drop(c);
            assert_paths(v.clone());
            assert!(search(decode(v).unwrap()).is_err());
        }
    }
}
fn result(args: &Search, state: Context, count: usize) -> Value {
    let mut output = json!({"schema_version":"evidence-rag-search.v1","status":"retrieved_source_verified","query":args.question,
        "selected_chunk_count":state.hits.len(),"candidate_count":count,"used_bytes":state.used,
        "budget_bytes":args.budget_bytes,"skipped_for_budget":state.skipped,"model_calls":0});
    output["hits"] = Value::Array(state.hits);
    output
}

#[cfg(test)]
mod stage_profile {
    use super::*;
    use std::time::Instant;

    // Manual diagnostic, excluded from normal regression execution. Time
    // the actual retrieval helpers independently without production probes.
    #[test]
    #[ignore = "manual RAG stage profile"]
    fn rag_stage_profile() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("corpus");
        std::fs::create_dir(&root).unwrap();
        let db = d.path().join("index.sqlite3");
        let entries: Vec<_> = (0..80)
            .map(|i| {
                let path = root.join(format!("source-{i:04}.md"));
                let mut text = format!("# Source {i}\n");
                for j in 0..8 {
                    text.push_str(&format!("## Procedure {j}\nVerify transaction rollback before recovery. Preserve the snapshot and artifact evidence.\n"));
                }
                std::fs::write(&path, text).unwrap();
                store::Entry {
                    name: format!("owner-{i:04}"),
                    path,
                    sha256: None,
                    references: vec![],
                    skipped_references: 0,
                }
            })
            .collect();
        store::rebuild(&db, entries, std::slice::from_ref(&root)).unwrap();
        let args = Search {
            db,
            roots: vec![root],
            question: "Verify transaction rollback snapshot recovery artifact evidence".into(),
            aliases: vec!["verify transaction".into()],
            ignored_terms: vec![],
            owners: vec![],
            dimensions: vec![],
            budget_bytes: 16000,
        };
        let expected = search(
            serde_json::from_value(json!({
                "db":args.db,"roots":args.roots,"question":args.question,
                "aliases":args.aliases,"budget_bytes":args.budget_bytes
            }))
            .unwrap(),
        )
        .unwrap();
        let mut samples = [vec![], vec![], vec![], vec![]];
        let mut selected = 0;
        let mut candidate_count = 0;
        for i in 0..23 {
            let t = Instant::now();
            let tokens = terms(&args.question, &args.aliases, &args.ignored_terms).unwrap();
            let conn = store::open(&args.db).unwrap();
            let open = t.elapsed();
            let t = Instant::now();
            let mut rows = candidates(&conn, &tokens, &args.owners, &args.dimensions, 256).unwrap();
            let query = t.elapsed();
            let t = Instant::now();
            for hit in &mut rows {
                rank(hit, &tokens).unwrap();
            }
            rows.sort_by(|a, b| {
                b["retrieval_score"]
                    .as_u64()
                    .cmp(&a["retrieval_score"].as_u64())
                    .then(a["chunk_id"].as_str().cmp(&b["chunk_id"].as_str()))
            });
            let ranking = t.elapsed();
            let t = Instant::now();
            candidate_count = rows.len();
            let state = assemble(&conn, rows, args.budget_bytes, &args.roots).unwrap();
            let assembly = t.elapsed();
            selected = state.hits.len();
            assert_eq!(result(&args, state, candidate_count), expected);
            if i >= 2 {
                for (values, elapsed) in samples.iter_mut().zip([open, query, ranking, assembly]) {
                    values.push(elapsed.as_secs_f64() * 1000.0);
                }
            }
        }
        let stages: serde_json::Map<_, _> = [
            "terms_open",
            "sqlite_candidates",
            "rank_sort",
            "verified_assembly",
        ]
        .into_iter()
        .zip(samples)
        .map(|(name, mut values)| {
            values.sort_by(f64::total_cmp);
            (
                name.to_owned(),
                json!({"p50_ms":values[values.len()/2],
                    "p95_ms":values[(values.len()*95).div_ceil(100)-1],"samples_ms":values}),
            )
        })
        .collect();
        println!(
            "RAG_STAGE_PROFILE={}",
            json!({"samples":21,"warmups":2,
            "candidates":candidate_count,"selected":selected,"stages":stages})
        );
    }
}

#[cfg(test)]
#[path = "retrieval/context_profile.rs"]
mod context_profile;

#[cfg(test)]
#[path = "retrieval/scale_profile.rs"]
mod scale_profile;
