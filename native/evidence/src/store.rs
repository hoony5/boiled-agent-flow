use crate::{common::*, markdown};
use regex::Regex;
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};
pub const VERSION: &str = "agent-flow-skill-rag-store.v1";
const SCHEMA: &str = include_str!("../schema.sql");
static REFERENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:references|scripts|assets)/[A-Za-z0-9_./~+\-]+").unwrap());
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub references: Vec<PathBuf>,
    #[serde(default)]
    pub skipped_references: u64,
}
#[derive(Default, Serialize)]
struct Stats {
    skills: u64,
    sources: u64,
    chunks: u64,
    facets: u64,
    relations: u64,
    skipped_references: u64,
}
fn target(path: &Path) -> Result<PathBuf> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    require(
        !linked(path)? && !linked(parent)?,
        "skill_rag_database_path_unsafe",
    )?;
    io(fs::create_dir_all(parent))?;
    let name = path.file_name().ok_or("skill_rag_database_path_unsafe")?;
    if path.exists() {
        absolute(path)
    } else {
        Ok(absolute(parent)?.join(name))
    }
}
pub fn rebuild(db: &Path, entries: Vec<Entry>, roots: &[PathBuf]) -> Result<Value> {
    require(entries.len() <= 50_000, "evidence_rag_source_count_limit")?;
    let dest = target(db)?;
    let replacing = dest.exists();
    if replacing {
        require(open(&dest).is_ok(), "skill_rag_refuse_overwrite_non_index")?;
    }
    let candidate = io(tempfile::Builder::new()
        .prefix(".evidence-build-")
        .tempfile_in(dest.parent().unwrap()))?
    .into_temp_path();
    let mut conn = sql(Connection::open(&candidate))?;
    sql(conn.execute_batch(SCHEMA))?;
    let stats = ingest(&mut conn, entries, roots)?;
    check(&conn)?;
    sql(conn.close().map_err(|(_, e)| e))?;
    require(!linked(&dest)?, "skill_rag_database_path_unsafe")?;
    if replacing {
        require(open(&dest).is_ok(), "skill_rag_refuse_overwrite_non_index")?;
        candidate.persist(&dest).map_err(|e| e.to_string())?;
    } else {
        candidate
            .persist_noclobber(&dest)
            .map_err(|e| e.to_string())?;
    }
    let mut result = json!(stats);
    result["status"] = json!("rebuilt");
    result["database"] = json!(display(&dest)?);
    Ok(result)
}
fn ingest(conn: &mut Connection, entries: Vec<Entry>, roots: &[PathBuf]) -> Result<Stats> {
    let roots = Roots::new(roots)?;
    let tx = sql(conn.transaction())?;
    let mut stats = Stats::default();
    for entry in entries {
        require(!entry.name.is_empty(), "evidence_rag_owner_required")?;
        let parsed = markdown::parse_guarded(&entry.path, entry.sha256.as_deref(), &roots)?;
        insert_source(&tx, &parsed, &entry.name, "skill", &mut stats)?;
        stats.skills += 1;
        stats.skipped_references += entry.skipped_references;
        attachments(&tx, &entry, &roots, &mut stats)?;
    }
    metadata(&tx, &stats)?;
    sql(tx.commit())?;
    Ok(stats)
}
fn attachments(conn: &Connection, entry: &Entry, roots: &Roots, stats: &mut Stats) -> Result<()> {
    if entry.references.is_empty() {
        return Ok(());
    }
    let root = absolute(
        entry
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    for path in &entry.references {
        require(
            !linked(path)? && absolute(path)?.starts_with(&root),
            "evidence_rag_reference_outside_source_tree",
        )?;
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let script = matches!(ext.as_str(), "py" | "sh" | "ps1" | "dart" | "rs");
        if !script
            && !matches!(
                ext.as_str(),
                "md" | "txt" | "json" | "yaml" | "yml" | "toml"
            )
        {
            continue;
        }
        match markdown::parse_guarded(path, None, roots) {
            Ok(parsed) => insert_source(
                conn,
                &parsed,
                &entry.name,
                if script { "script" } else { "reference" },
                stats,
            )?,
            Err(e) if e.contains("outside_allowed_roots") => return Err(e),
            Err(_) => stats.skipped_references += 1,
        }
    }
    Ok(())
}
fn cached_execute(conn: &Connection, query: &str, params: impl rusqlite::Params) -> Result<usize> {
    sql(sql(conn.prepare_cached(query))?.execute(params))
}
fn insert_source(
    conn: &Connection,
    parsed: &Value,
    owner: &str,
    kind: &str,
    stats: &mut Stats,
) -> Result<()> {
    cached_execute(conn, "INSERT INTO source_documents (skill_name,source_path,kind,source_sha256,source_bytes,description,description_origin,metadata_json) VALUES (?,?,?,?,?,?,?,?)",
        params![owner,fields(parsed,"path")?,kind,fields(parsed,"source_sha256")?,parsed["source_bytes"].as_i64(),fields(parsed,"description")?,fields(parsed,"description_origin")?,parsed["metadata"].to_string()])?;
    let source_id = conn.last_insert_rowid();
    stats.sources += 1;
    let mut previous = None;
    let mut headings = BTreeMap::new();
    let desc = fields(parsed, "description")?;
    for (ordinal, chunk) in arr(parsed, "chunks")?.iter().enumerate() {
        let path: Vec<&str> = Deserialize::deserialize(&chunk["heading_path"])
            .map_err(|e| format!("invalid_request: {e}"))?;
        insert_chunk(conn, source_id, owner, desc, ordinal, chunk, &path, stats)?;
        relations(conn, chunk, path, &mut previous, &mut headings, stats)?;
    }
    Ok(())
}
fn insert_chunk(
    conn: &Connection,
    source: i64,
    owner: &str,
    desc: &str,
    ordinal: usize,
    c: &Value,
    headings: &[&str],
    stats: &mut Stats,
) -> Result<()> {
    let id = fields(c, "chunk_id")?;
    let content = fields(c, "content")?;
    let facets = c["facets"].as_object().ok_or("invalid_facets")?;
    cached_execute(conn, "INSERT INTO source_chunks (chunk_id,source_id,ordinal,heading_path_json,start_line,end_line,start_char,end_char,start_byte,end_byte,content_sha256,content,facets_json) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![id,source,ordinal as i64,c["heading_path"].to_string(),c["start_line"].as_i64(),c["end_line"].as_i64(),c["start_char"].as_i64(),c["end_char"].as_i64(),c["start_byte"].as_i64(),c["end_byte"].as_i64(),fields(c,"content_sha256")?,content,c["facets"].to_string()])?;
    let names = markdown::FACETS
        .iter()
        .map(|(n, _)| n.as_str())
        .filter(|n| facets.contains_key(*n))
        .collect::<Vec<_>>()
        .join(" ");
    cached_execute(
        conn,
        "INSERT INTO chunk_fts VALUES (?,?,?,?,?,?)",
        params![id, owner, desc, headings.join(" / "), names, content],
    )?;
    for (name, evidence) in facets {
        cached_execute(
            conn,
            "INSERT INTO chunk_facets VALUES (?,?,?)",
            params![id, name, evidence.to_string()],
        )?;
        stats.facets += 1;
    }
    stats.chunks += 1;
    Ok(())
}
fn edge(
    conn: &Connection,
    origin: &str,
    kind: &str,
    to: Option<&str>,
    path: Option<&str>,
    stats: &mut Stats,
) -> Result<()> {
    cached_execute(
        conn,
        "INSERT OR IGNORE INTO chunk_relations VALUES (?,?,?,?,?)",
        params![origin, kind, to, path, "observed_source_structure"],
    )?;
    stats.relations += 1;
    Ok(())
}
fn relations<'a>(
    conn: &Connection,
    c: &'a Value,
    path: Vec<&'a str>,
    previous: &mut Option<&'a str>,
    headings: &mut BTreeMap<Vec<&'a str>, &'a str>,
    stats: &mut Stats,
) -> Result<()> {
    let id = fields(c, "chunk_id")?;
    if let Some(before) = previous {
        edge(conn, before, "next_section", Some(id), None, stats)?;
    }
    if path.len() > 1 {
        if let Some(parent) = headings.get(&path[..path.len() - 1]) {
            edge(conn, id, "parent_section", Some(parent), None, stats)?;
        }
    }
    headings.entry(path).or_insert(id);
    *previous = Some(id);
    let content = fields(c, "content")?;
    let refs: BTreeSet<_> = REFERENCE
        .find_iter(content)
        .filter(|m| {
            !content[..m.start()]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        })
        .map(|m| m.as_str())
        .collect();
    for value in refs {
        let v = value.trim_end_matches(['.', ',', ';', ':']);
        if safe_relative(v, false).is_ok() {
            edge(conn, id, "declared_reference", None, Some(v), stats)?;
        }
    }
    Ok(())
}
fn spaced(v: &Value) -> String {
    let mut result = String::new();
    let mut quoted = false;
    let mut escape = false;
    for c in v.to_string().chars() {
        result.push(c);
        if quoted {
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                quoted = false;
            }
        } else if c == '"' {
            quoted = true;
        } else if matches!(c, ':' | ',') {
            result.push(' ');
        }
    }
    result
}
fn metadata(conn: &Connection, stats: &Stats) -> Result<()> {
    let values = [
        ("store_version", VERSION.to_owned()),
        ("chunk_version", markdown::VERSION.into()),
        ("facet_version", markdown::FACET_VERSION.into()),
        ("schema_sha256", sha(SCHEMA.as_bytes())),
        ("build_stats", spaced(&json!(stats))),
    ];
    for (name, value) in values {
        cached_execute(
            conn,
            "INSERT INTO index_metadata VALUES (?,?)",
            params![name, value],
        )?;
    }
    Ok(())
}
fn check(conn: &Connection) -> Result<()> {
    let ok: String = sql(conn.query_row("PRAGMA quick_check", [], |r| r.get(0)))?;
    require(ok == "ok", "skill_rag_sqlite_corrupt")?;
    let mut s = sql(conn.prepare("PRAGMA foreign_key_check"))?;
    let mut rows = sql(s.query([]))?;
    require(sql(rows.next())?.is_none(), "skill_rag_foreign_key_invalid")
}
pub fn open(db: &Path) -> Result<Connection> {
    require(
        !linked(db)? && db.is_file(),
        "skill_rag_index_missing_or_unsafe",
    )?;
    let conn = sql(Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    ))?;
    let version: std::result::Result<String, _> = conn.query_row(
        "SELECT value FROM index_metadata WHERE name='store_version'",
        [],
        |r| r.get(0),
    );
    require(
        version.ok().as_deref() == Some(VERSION),
        "skill_rag_index_version_mismatch",
    )?;
    Ok(conn)
}
pub fn info(db: &Path) -> Result<Value> {
    let conn = open(db)?;
    let mut stmt = sql(conn.prepare("SELECT name,value FROM index_metadata"))?;
    let mut rows = sql(stmt.query([]))?;
    let mut result = BTreeMap::<String, String>::new();
    while let Some(row) = sql(rows.next())? {
        result.insert(sql(row.get(0))?, sql(row.get(1))?);
    }
    Ok(json!(result))
}
pub fn verify(db: &Path, roots: &[PathBuf]) -> Result<Value> {
    let conn = open(db)?;
    let roots = Roots::new(roots)?;
    let mut stmt = sql(conn.prepare("SELECT source_path,source_sha256 FROM source_documents"))?;
    let mut rows = sql(stmt.query([]))?;
    let mut count = 0;
    while let Some(row) = sql(rows.next())? {
        let path: String = sql(row.get(0))?;
        let digest: String = sql(row.get(1))?;
        source_verified_guarded(Path::new(&path), &digest, &roots)?;
        count += 1;
    }
    Ok(json!({"status":"all_sources_sha_verified","sources":count}))
}

#[cfg(test)]
#[path = "store/cache_profile.rs"]
mod cache_profile;
