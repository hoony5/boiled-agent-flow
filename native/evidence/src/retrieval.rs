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
    let ignored: BTreeSet<_> = stop.iter().collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for word in TERM
        .find_iter(query)
        .map(|m| m.as_str())
        .chain(aliases.iter().map(String::as_str))
    {
        let word = word.to_lowercase();
        if (2..=40).contains(&word.chars().count())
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
fn rank(hit: &mut Value, tokens: &[String]) -> Result<()> {
    let headings: Vec<String> = decode(hit["heading_path"].clone())?;
    let title = format!("{} {}", fields(hit, "skill_name")?, headings.join(" ")).to_lowercase();
    let desc = fields(hit, "description")?.to_lowercase();
    let content = fields(hit, "content")?.to_lowercase();
    let (terms, score, _) = score_fields(&title, &desc, &content, tokens);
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

#[cfg(test)]
mod rank_tests {
    use super::*;
    use proptest::prelude::*;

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
    let best = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut lookup = BTreeMap::new();
    let mut order = Vec::new();
    for (i, h) in hits.iter().enumerate() {
        if scores[i] < 5f64.max(best * 0.68) {
            continue;
        }
        let owner = fields(h, owner_key)?;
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
fn unpack(row: &Row<'_>) -> Result<Value> {
    let text = |i| -> Result<String> { sql(row.get(i)) };
    let number = |i| -> Result<i64> { sql(row.get(i)) };
    let parse = |i| -> Result<Value> {
        serde_json::from_str(&text(i)?).map_err(|_| "invalid_index_json".into())
    };
    let rank: f64 = sql(row.get(17))?;
    require(rank.is_finite(), "invalid_index_rank")?;
    // Move the strings and parsed values directly into the returned object.
    Ok(Value::Object(
        [
            ("chunk_id", Value::from(text(0)?)),
            ("source_id", Value::from(number(1)?)),
            ("heading_path", parse(2)?),
            ("start_line", Value::from(number(3)?)),
            ("end_line", Value::from(number(4)?)),
            ("start_char", Value::from(number(5)?)),
            ("end_char", Value::from(number(6)?)),
            ("start_byte", Value::from(number(7)?)),
            ("end_byte", Value::from(number(8)?)),
            ("content_sha256", Value::from(text(9)?)),
            ("content", Value::from(text(10)?)),
            ("facets", parse(11)?),
            ("skill_name", Value::from(text(12)?)),
            ("source_path", Value::from(text(13)?)),
            ("source_sha256", Value::from(text(14)?)),
            ("kind", Value::from(text(15)?)),
            ("description", Value::from(text(16)?)),
            ("fts_rank", Value::from(rank)),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect(),
    ))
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
    let (owners, dims) = filters(owners, dimensions, limit)?;
    if tokens.is_empty() {
        return Ok(vec![]);
    }
    let mut q=format!("SELECT {COLUMNS},bm25(chunk_fts,0,3,2,2,1,1) AS rank FROM chunk_fts JOIN source_chunks c ON c.chunk_id=chunk_fts.chunk_id JOIN source_documents s ON s.id=c.source_id WHERE chunk_fts MATCH ? ");
    if !dims.is_empty() {
        q+=&format!("AND EXISTS (SELECT 1 FROM chunk_facets f WHERE f.chunk_id=c.chunk_id AND f.dimension IN ({})) ",placeholders(dims.len()));
    }
    if !owners.is_empty() {
        q += &format!("AND s.skill_name IN ({}) ", placeholders(owners.len()));
    }
    q += "ORDER BY rank LIMIT ?";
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
        out.push(unpack(r)?);
    }
    Ok(out)
}
pub fn nearest_guard(conn: &Connection, hit: &Value) -> Result<Option<Value>> {
    let q=format!("SELECT {COLUMNS},0.0 FROM source_chunks c JOIN source_documents s ON s.id=c.source_id WHERE c.source_id=? AND c.chunk_id<>? AND EXISTS (SELECT 1 FROM chunk_facets f WHERE f.chunk_id=c.chunk_id AND f.dimension IN ('constraint','precondition')) ORDER BY abs(c.start_line-?) LIMIT 1");
    let mut stmt = sql(conn.prepare_cached(&q))?;
    let mut rows = sql(stmt.query(rusqlite::params![
        hit["source_id"].as_i64(),
        fields(hit, "chunk_id")?,
        hit["start_line"].as_i64()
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
fn guard_needed(hit: &Value) -> bool {
    let facets = &hit["facets"];
    (!facets["procedure"].is_null() || !facets["tool_command"].is_null())
        && facets["constraint"].is_null()
        && facets["precondition"].is_null()
}
// Only search() owns a stable read snapshot. Do not cache guard decisions
// for the caller-owned assemble() API, which may run in autocommit mode.
struct GuardIndex {
    counts: BTreeMap<i64, i64>,
    single: BTreeMap<i64, Value>,
}
impl GuardIndex {
    fn load(conn: &Connection, rows: &[Value], order: &[usize]) -> Result<Self> {
        let sources: BTreeSet<i64> = order
            .iter()
            .map(|&i| &rows[i])
            .filter(|hit| guard_needed(hit))
            .filter_map(|hit| hit["source_id"].as_i64())
            .collect();
        let mut counts = BTreeMap::new();
        if !sources.is_empty() {
            let q = format!("SELECT c.source_id,count(*) FROM source_chunks c JOIN source_documents s ON s.id=c.source_id WHERE c.source_id IN ({}) AND EXISTS (SELECT 1 FROM chunk_facets f WHERE f.chunk_id=c.chunk_id AND f.dimension IN ('constraint','precondition')) GROUP BY c.source_id", placeholders(sources.len()));
            let mut stmt = sql(conn.prepare_cached(&q))?;
            let mut found = sql(stmt.query(params_from_iter(sources)))?;
            while let Some(row) = sql(found.next())? {
                counts.insert(sql(row.get(0))?, sql(row.get(1))?);
            }
        }
        Ok(Self {
            counts,
            single: BTreeMap::new(),
        })
    }

    fn nearest<'a>(
        &'a mut self,
        conn: &Connection,
        hit: &Value,
    ) -> Result<Option<std::borrow::Cow<'a, Value>>> {
        use std::{borrow::Cow, collections::btree_map::Entry};
        let Some(source) = hit["source_id"].as_i64() else {
            return nearest_guard(conn, hit).map(|v| v.map(Cow::Owned));
        };
        match self.counts.get(&source).copied().unwrap_or(0) {
            0 => Ok(None),
            1 => match self.single.entry(source) {
                Entry::Vacant(entry) => {
                    // SQL still decides and decodes the first selected row.
                    // None may mean the sole guard is the hit itself.
                    Ok(nearest_guard(conn, hit)?.map(|v| Cow::Borrowed(&*entry.insert(v))))
                }
                Entry::Occupied(entry) => {
                    let parent = entry.into_mut();
                    if fields(parent, "chunk_id")? == fields(hit, "chunk_id")? {
                        return Ok(None);
                    }
                    // SQL abs(i64::MIN) raises an error. Preserve the
                    // legacy query on extreme or unexpected line values.
                    let ordinary = parent["start_line"]
                        .as_i64()
                        .zip(hit["start_line"].as_i64())
                        .and_then(|(p, h)| p.checked_sub(h))
                        .is_some_and(|d| d != i64::MIN);
                    if ordinary {
                        Ok(Some(Cow::Borrowed(parent)))
                    } else {
                        nearest_guard(conn, hit).map(|v| v.map(Cow::Owned))
                    }
                }
            },
            // Keep the exact original distance/tie selection for multiple
            // guards. Do not pre-decode any unselected row.
            _ => nearest_guard(conn, hit).map(|v| v.map(Cow::Owned)),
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

type Cache = BTreeMap<(PathBuf, String), Vec<u8>>;
fn verify_hit(hit: &Value, roots: &Roots, cache: &mut Cache) -> Result<()> {
    let path = PathBuf::from(fields(hit, "source_path")?);
    let digest = fields(hit, "source_sha256")?;
    let raw = match cache.entry((path, digest.to_owned())) {
        std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::btree_map::Entry::Vacant(entry) => {
            let (path, pin) = entry.key();
            let raw = source_verified_guarded(path, pin, roots)?;
            entry.insert(raw)
        }
    };
    let start = hit["start_byte"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or("skill_rag_chunk_source_mismatch")?;
    let end = hit["end_byte"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or("skill_rag_chunk_source_mismatch")?;
    let content = raw
        .get(start..end)
        .ok_or("skill_rag_chunk_source_mismatch")?;
    require(
        content == fields(hit, "content")?.as_bytes() && {
            let pin = fields(hit, "content_sha256")?;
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
    let mut context = Context::default();
    let mut seen = BTreeSet::new();
    let mut cache = Cache::new();
    let roots = Roots::new(roots)?;
    let order = diversity(&ranked, "retrieval_score", "skill_name")?;
    // If the optimization query fails (e.g. a malformed index), retain the
    // original per-hit query and its failure/validation behavior.
    let mut guards = if snapshot {
        GuardIndex::load(conn, &ranked, &order).ok()
    } else {
        None
    };
    for i in order {
        let hit = std::mem::take(&mut ranked[i]);
        let id = fields(&hit, "chunk_id")?;
        if seen.contains(id) {
            continue;
        }
        let guard = if guard_needed(&hit) {
            let parent = match &mut guards {
                Some(guards) => guards.nearest(conn, &hit)?,
                None => nearest_guard(conn, &hit)?.map(std::borrow::Cow::Owned),
            };
            match parent {
                Some(parent) if !seen.contains(fields(&parent, "chunk_id")?) => Some(parent),
                _ => None,
            }
        } else {
            None
        };
        let chosen = guard
            .iter()
            .map(|v| v.as_ref())
            .chain(std::iter::once(&hit));
        let cost = cost(chosen.clone())?;
        if cost > budget - context.used {
            context.skipped += 1;
            continue;
        }
        for row in chosen {
            verify_hit(row, &roots, &mut cache)?;
            seen.insert(fields(row, "chunk_id")?.to_owned());
        }
        context.used += cost;
        context.hits.extend(
            guard
                .map(|v| v.into_owned())
                .into_iter()
                .chain(std::iter::once(hit)),
        );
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
    let mut rows = candidates(&tx, &tokens, &args.owners, &args.dimensions, 256)?;
    for hit in &mut rows {
        rank(hit, &tokens)?;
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
