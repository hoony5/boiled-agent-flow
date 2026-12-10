use crate::common::*;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};
pub const VERSION: &str = "agent-flow-skill-chunks.v1";
pub const FACET_VERSION: &str = "agent-flow-skill-facets.v1";
pub const MAX_CHARS: usize = 3400;
static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(#{1,6})\s+(.+?)\s*#*\s*$").unwrap());
static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*([\x60~]{3,})").unwrap());
pub static FACETS: LazyLock<Vec<(String, Regex)>> = LazyLock::new(|| {
    let pairs: Vec<(String, String)> =
        serde_json::from_str(include_str!("../facet_terms.json")).unwrap();
    pairs
        .into_iter()
        .map(|(name, pattern)| (name, Regex::new(&format!("(?i){pattern}")).unwrap()))
        .collect()
});
pub fn dimensions() -> Vec<String> {
    FACETS.iter().map(|(n, _)| n.clone()).collect()
}
// Internal parse types. Persisted JSON members are declared in the same
// lexical order as serde_json's historical sorted Value maps.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct FacetMatch {
    pub end_char: usize,
    pub start_char: usize,
    pub text: String,
}
pub(crate) type Facets = BTreeMap<String, Vec<FacetMatch>>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Metadata {
    pub description: String,
    pub description_origin: String,
    pub frontmatter_sha256: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Chunk {
    pub chunk_id: String,
    pub content: String,
    pub content_sha256: String,
    pub end_byte: usize,
    pub end_char: usize,
    pub end_line: usize,
    pub facets: Facets,
    pub heading_path: Vec<String>,
    pub start_byte: usize,
    pub start_char: usize,
    pub start_line: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct ParsedDocument {
    pub path: String,
    pub source_sha256: String,
    pub source_bytes: usize,
    pub metadata: Metadata,
    pub chunks: Vec<Chunk>,
}

pub(crate) fn wire_facets(facets: Facets) -> Value {
    Value::Object(
        facets
            .into_iter()
            .map(|(name, matches)| {
                let entries = matches
                    .into_iter()
                    .map(|m| {
                        Value::Object(
                            [
                                ("end_char".into(), Value::from(m.end_char)),
                                ("start_char".into(), Value::from(m.start_char)),
                                ("text".into(), Value::String(m.text)),
                            ]
                            .into_iter()
                            .collect(),
                        )
                    })
                    .collect();
                (name, Value::Array(entries))
            })
            .collect(),
    )
}

impl Chunk {
    fn into_wire(self) -> Value {
        Value::Object(
            [
                ("chunk_id".into(), Value::String(self.chunk_id)),
                ("content".into(), Value::String(self.content)),
                ("content_sha256".into(), Value::String(self.content_sha256)),
                ("end_byte".into(), Value::from(self.end_byte)),
                ("end_char".into(), Value::from(self.end_char)),
                ("end_line".into(), Value::from(self.end_line)),
                ("facets".into(), wire_facets(self.facets)),
                (
                    "heading_path".into(),
                    Value::Array(self.heading_path.into_iter().map(Value::String).collect()),
                ),
                ("start_byte".into(), Value::from(self.start_byte)),
                ("start_char".into(), Value::from(self.start_char)),
                ("start_line".into(), Value::from(self.start_line)),
            ]
            .into_iter()
            .collect(),
        )
    }
}

impl ParsedDocument {
    fn into_wire(self) -> Value {
        let mut output = json!({"schema_version": VERSION, "facet_version": FACET_VERSION,
            "name": self.metadata.name, "description": self.metadata.description,
            "description_origin": self.metadata.description_origin, "path": self.path,
            "source_sha256": self.source_sha256, "source_bytes": self.source_bytes});
        output["metadata"] =
            serde_json::to_value(self.metadata).expect("typed metadata serializes");
        output["chunks"] = Value::Array(self.chunks.into_iter().map(Chunk::into_wire).collect());
        output
    }
}

pub fn classify(text: &str, offset: usize) -> Value {
    wire_facets(classify_typed(text, offset))
}

fn classify_typed(text: &str, offset: usize) -> Facets {
    let mut result = BTreeMap::new();
    // ASCII offsets are byte offsets; Unicode retains scalar counting.
    let ascii = text.is_ascii();
    let char_at = |byte: usize| {
        if ascii {
            byte
        } else {
            text[..byte].chars().count()
        }
    };
    for (name, pat) in FACETS.iter() {
        let found: Vec<_> = pat
            .find_iter(text)
            .take(3)
            .map(|m| FacetMatch {
                text: m.as_str().to_owned(),
                start_char: offset + char_at(m.start()),
                end_char: offset + char_at(m.end()),
            })
            .collect();
        if !found.is_empty() {
            result.insert(name.clone(), found);
        }
    }
    result
}
fn lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut begin = 0;
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if matches!(
            c,
            '\n' | '\r'
                | '\u{b}'
                | '\u{c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        ) {
            let mut end = i + c.len_utf8();
            if c == '\r' && it.peek().is_some_and(|(_, v)| *v == '\n') {
                end = it.next().unwrap().0 + 1;
            }
            out.push(&text[begin..end]);
            begin = end;
        }
    }
    if begin < text.len() {
        out.push(&text[begin..]);
    }
    out
}
fn frontmatter(lines: &[&str]) -> Result<usize> {
    if lines
        .first()
        .is_none_or(|l| l.trim_matches(['\u{feff}', ' ', '\t', '\r', '\n']) != "---")
    {
        return Ok(0);
    }
    for (i, l) in lines.iter().enumerate().take(400).skip(1) {
        if matches!(l.trim(), "---" | "...") {
            return Ok(i + 1);
        }
    }
    Err("skill_rag_frontmatter_unclosed".into())
}
fn scalar(lines: &[&str], key: &str) -> String {
    let prefix = format!("{key}:");
    for (i, line) in lines.iter().enumerate() {
        if let Some(value) = line.strip_prefix(&prefix) {
            let raw = value.trim();
            if matches!(raw, ">" | ">-" | ">+" | "|" | "|-" | "|+") {
                let values: Vec<_> = lines
                    .iter()
                    .skip(i + 1)
                    .take_while(|l| l.chars().next().is_some_and(char::is_whitespace))
                    .map(|l| l.trim())
                    .collect();
                return values
                    .join(if raw.starts_with('>') { " " } else { "\n" })
                    .trim()
                    .to_owned();
            }
            return raw
                .trim_matches([' ', '\'', '"', '\t', '\r', '\n'])
                .to_owned();
        }
    }
    String::new()
}
fn fence(line: &str, current: Option<char>) -> (bool, Option<char>) {
    // The expression requires an ASCII fence character.
    if !line.contains(['`', '~']) {
        return (false, current);
    }
    if let Some(m) = FENCE.captures(line) {
        let ch = m[1].chars().next().unwrap();
        return (
            true,
            if current == Some(ch) {
                None
            } else {
                current.or(Some(ch))
            },
        );
    }
    (false, current)
}
type Mark<'a> = (usize, Vec<&'a str>);
fn marks<'a>(lines: &[&'a str], front: usize) -> Vec<Mark<'a>> {
    let mut stack: Vec<(usize, &str)> = Vec::new();
    let mut out = vec![(front, vec![])];
    let mut state = None;
    for (i, line) in lines.iter().enumerate().skip(front) {
        let (marker, next) = fence(line, state);
        state = next;
        if marker || state.is_some() {
            continue;
        }
        if !line.starts_with('#') {
            continue;
        }
        if let Some(h) = HEAD.captures(line) {
            let level = h[1].len();
            stack.retain(|(n, _)| *n < level);
            stack.push((level, h.get(2).unwrap().as_str().trim()));
            out.push((i, stack.iter().map(|(_, name)| *name).collect()));
        }
    }
    out
}
fn spans(lines: &[&str], offset: &Offsets, begin: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = begin;
    let mut len = 0;
    let mut state = None;
    for (i, line) in lines.iter().enumerate().take(end).skip(begin) {
        let n = offset.chars[i + 1] - offset.chars[i];
        if len != 0 && len + n > MAX_CHARS && state.is_none() {
            out.push((start, i));
            start = i;
            len = 0;
        }
        len += n;
        state = fence(line, state).1;
    }
    if start < end {
        out.push((start, end));
    }
    out
}
struct Offsets {
    chars: Vec<usize>,
    bytes: Vec<usize>,
}
impl Offsets {
    fn new(lines: &[&str]) -> Self {
        let mut chars = Vec::with_capacity(lines.len() + 1);
        let mut bytes = Vec::with_capacity(lines.len() + 1);
        chars.push(0);
        bytes.push(0);
        for l in lines {
            chars.push(
                chars.last().unwrap()
                    + if l.is_ascii() {
                        l.len()
                    } else {
                        l.chars().count()
                    },
            );
            bytes.push(bytes.last().unwrap() + l.len());
        }
        Self { chars, bytes }
    }
}
fn chunk_borrowed(
    text: &str,
    offset: &Offsets,
    start: usize,
    end: usize,
    headings: &[&str],
    key: &str,
) -> Chunk {
    let (a, b) = (offset.bytes[start], offset.bytes[end]);
    let content = &text[a..b];
    let content_sha = sha(content.as_bytes());
    use sha2::{Digest, Sha256};
    use std::io::Write;
    struct HashWriter(Sha256);
    impl Write for HashWriter {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.update(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = HashWriter(Sha256::new());
    write!(writer, "{key}:{a}:{content_sha}").expect("hash writer cannot fail");
    let id = format!("{:x}", writer.0.finalize());
    Chunk {
        chunk_id: id,
        content: content.to_owned(),
        content_sha256: content_sha,
        heading_path: headings.iter().map(|s| (*s).to_owned()).collect(),
        start_line: start + 1,
        end_line: end,
        start_char: offset.chars[start],
        end_char: offset.chars[end],
        start_byte: a,
        end_byte: b,
        facets: classify_typed(content, offset.chars[start]),
    }
}
#[cfg(test)]
fn chunk(
    text: &str,
    offset: &Offsets,
    start: usize,
    end: usize,
    headings: &[String],
    key: &str,
) -> Chunk {
    let (a, b) = (offset.bytes[start], offset.bytes[end]);
    let content = &text[a..b];
    let content_sha = sha(content.as_bytes());
    let id = sha(format!("{key}:{a}:{content_sha}").as_bytes());
    Chunk {
        chunk_id: id,
        content: content.to_owned(),
        content_sha256: content_sha,
        heading_path: headings.to_vec(),
        start_line: start + 1,
        end_line: end,
        start_char: offset.chars[start],
        end_char: offset.chars[end],
        start_byte: a,
        end_byte: b,
        facets: classify_typed(content, offset.chars[start]),
    }
}
fn chunks(text: &str, lines: &[&str], front: usize, key: &str) -> Vec<Chunk> {
    let marks = marks(lines, front);
    let offset = Offsets::new(lines);
    let mut out = Vec::new();
    for (i, (begin, head)) in marks.iter().enumerate() {
        let end = marks.get(i + 1).map_or(lines.len(), |(n, _)| *n);
        if *begin == end {
            continue;
        }
        if offset.chars[end] - offset.chars[*begin] <= MAX_CHARS {
            out.push(chunk_borrowed(text, &offset, *begin, end, head, key));
        } else {
            for (start, stop) in spans(lines, &offset, *begin, end) {
                out.push(chunk_borrowed(text, &offset, start, stop, head, key));
            }
        }
    }
    out
}
pub fn parse(path: &Path, pin: Option<&str>, roots: &[PathBuf]) -> Result<Value> {
    parse_guarded(path, pin, &Roots::new(roots)?).map(ParsedDocument::into_wire)
}
pub(crate) fn parse_guarded(
    path: &Path,
    pin: Option<&str>,
    roots: &Roots,
) -> Result<ParsedDocument> {
    let (canonical, raw) = source_guarded(path, pin, roots, "skill_rag_source_sha_drift")?;
    let digest = pin
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| sha(&raw));
    parse_snapshot(path, &raw, &canonical, &digest)
}

// Only crate-internal callers with a freshly guarded snapshot may use this.
pub(crate) fn parse_snapshot(
    path: &Path,
    raw: &[u8],
    canonical: &Path,
    source_sha: &str,
) -> Result<ParsedDocument> {
    let text = std::str::from_utf8(raw).map_err(|_| "skill_rag_source_not_utf8")?;
    let lines = lines(text);
    let front = frontmatter(&lines)?;
    let mut name = scalar(&lines[..front], "name");
    if name.is_empty() {
        name = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_owned();
    }
    let description = scalar(&lines[..front], "description");
    let origin = if description.is_empty() {
        "unprovided"
    } else {
        "frontmatter"
    };
    let metadata = Metadata {
        name,
        description,
        description_origin: origin.into(),
        frontmatter_sha256: sha(&raw[..lines[..front].iter().map(|line| line.len()).sum::<usize>()]),
    };
    let canonical = display(canonical)?;
    let key = sha(format!("{canonical}:{source_sha}").as_bytes());
    Ok(ParsedDocument {
        path: canonical,
        source_sha256: source_sha.to_owned(),
        source_bytes: raw.len(),
        metadata,
        chunks: chunks(text, &lines, front, &key),
    })
}

#[cfg(test)]
mod facet_properties {
    use super::*;
    use proptest::prelude::*;
    fn legacy(text: &str, offset: usize) -> Value {
        let mut result = serde_json::Map::new();
        for (name, pat) in FACETS.iter() {
            let found: Vec<_> = pat
                .find_iter(text)
                .take(3)
                .map(|m| {
                    json!({
                        "text":m.as_str(),
                        "start_char":offset+text[..m.start()].chars().count(),
                        "end_char":offset+text[..m.end()].chars().count(),
                    })
                })
                .collect();
            if !found.is_empty() {
                result.insert(name.clone(), Value::Array(found));
            }
        }
        Value::Object(result)
    }
    proptest! {
        #[test]
        fn ascii_offsets_match_legacy(
            fragments in prop::collection::vec(prop_oneof![
                Just("verify transaction rollback procedure "),
                Just("설계 구조 제약 성능 테스트 "),
                Just("DO NOT implement before you setup "),
                Just("café Ελληνικά 😀\r\n"),
                Just("references/guide.md cargo test --release "),
                Just("no recognized words 12345 ")
            ],0..40),
            noise in ".{0,128}",
            offset in 0usize..10_000,
        ) {
            let text=fragments.concat()+&noise;
            prop_assert_eq!(classify(&text,offset),legacy(&text,offset));
        }
    }
}

#[cfg(test)]
mod chunk_split_properties {
    use super::*;
    use proptest::prelude::*;

    fn old_fence(line: &str, current: Option<char>) -> (bool, Option<char>) {
        if let Some(m) = FENCE.captures(line) {
            let ch = m[1].chars().next().unwrap();
            (
                true,
                if current == Some(ch) {
                    None
                } else {
                    current.or(Some(ch))
                },
            )
        } else {
            (false, current)
        }
    }

    fn old_chunks(text: &str, lines: &[&str], front: usize, key: &str) -> Vec<Chunk> {
        let mut stack = Vec::<(usize, String)>::new();
        let mut marks = vec![(front, vec![])];
        let mut state = None;
        for (i, line) in lines.iter().enumerate().skip(front) {
            let (marker, next) = old_fence(line, state);
            state = next;
            if marker || state.is_some() {
                continue;
            }
            if let Some(h) = HEAD.captures(line) {
                let level = h[1].len();
                stack.retain(|(n, _)| *n < level);
                stack.push((level, h[2].trim().to_owned()));
                marks.push((i, stack.iter().map(|(_, s)| s.clone()).collect()));
            }
        }
        let offset = Offsets::new(lines);
        let mut out = vec![];
        for (i, (begin, head)) in marks.iter().enumerate() {
            let end = marks.get(i + 1).map_or(lines.len(), |(n, _)| *n);
            let mut start = *begin;
            let mut len = 0;
            let mut state = None;
            for (j, line) in lines.iter().enumerate().take(end).skip(*begin) {
                let n = line.chars().count();
                if len != 0 && len + n > MAX_CHARS && state.is_none() {
                    out.push(chunk(text, &offset, start, j, head, key));
                    start = j;
                    len = 0;
                }
                len += n;
                state = old_fence(line, state).1;
            }
            if start < end {
                out.push(chunk(text, &offset, start, end, head, key));
            }
        }
        out
    }

    proptest! {
        #[test]
        fn short_sections_and_reused_offsets_preserve_legacy_chunks(
            pieces in prop::collection::vec(
                (prop::sample::select(vec!["# Recovery", "## Procedure", "###### Head ####", "  # not a heading", "   ~~~", "\x60\x60\x60rust", "\x60\x60~", "~~~", "### inside", "한국어 😀", "ordinary", ""]),
                 prop::sample::select(vec!["\n", "\r\n", "\r", "\u{2028}"]), 0usize..25), 1..40),
            large in any::<bool>()
        ){
            let mut text = String::new();
            for (line, nl, repeats) in pieces {
                text.push_str(line);
                text.push_str(nl);
                if large && repeats > 10 {
                    text.push_str(&"검증 😀 ".repeat(repeats * 45));
                    text.push_str(nl);
                }
            }
            let rows = lines(&text);
            let before = old_chunks(&text, &rows, 0, "test");
            prop_assert_eq!(chunks(&text, &rows, 0, "test"), before);
        }
    }
}
