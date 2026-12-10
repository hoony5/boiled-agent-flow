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
mod rebuild_cache;
pub use rebuild_cache::{CacheReport, RebuildCache};
mod prefix_index;
pub use prefix_index::{PinnedCheckpoint, VerifiedPrefixIndex};

pub const VERSION: &str = "agent-flow-skill-rag-store.v1";
const SCHEMA: &str = include_str!("../schema.sql");
pub const VERSION_V2: &str = "agent-flow-skill-rag-store.v2";
const SCHEMA_V2: &str = include_str!("../schema_v2.sql");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    V1,
    V2,
}
impl Format {
    fn version(self) -> &'static str {
        match self {
            Self::V1 => VERSION,
            Self::V2 => VERSION_V2,
        }
    }
    fn schema(self) -> &'static str {
        match self {
            Self::V1 => SCHEMA,
            Self::V2 => SCHEMA_V2,
        }
    }
    fn schema_pin(self) -> String {
        match self {
            Self::V1 => sha(SCHEMA.as_bytes()),
            // A portable pin independent of the checkout newline policy.
            Self::V2 => sha(SCHEMA_V2.replace("\r\n", "\n").as_bytes()),
        }
    }
}

fn read_metadata(conn: &Connection, name: &str) -> Result<String> {
    sql(conn.query_row(
        "SELECT value FROM index_metadata WHERE name=?",
        [name],
        |r| r.get(0),
    ))
}

fn schema_shape(conn: &Connection) -> Result<String> {
    let mut statement = sql(conn.prepare(
        "SELECT type,name,tbl_name,sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY type,name",
    ))?;
    let mut rows = sql(statement.query([]))?;
    let mut shape = Vec::new();
    while let Some(row) = sql(rows.next())? {
        let definition: String = sql(row.get(3))?;
        shape.push((
            sql(row.get::<_, String>(0))?,
            sql(row.get::<_, String>(1))?,
            sql(row.get::<_, String>(2))?,
            definition.replace("\r\n", "\n"),
        ));
    }
    Ok(sha(json!(shape).to_string().as_bytes()))
}
static V2_SHAPE: LazyLock<Result<String>> = LazyLock::new(|| {
    let conn = sql(Connection::open_in_memory())?;
    sql(conn.execute_batch(SCHEMA_V2))?;
    schema_shape(&conn)
});

fn validate_v2(conn: &Connection) -> Result<()> {
    for (key, value) in [
        ("schema_sha256", Format::V2.schema_pin()),
        ("chunk_version", markdown::VERSION.into()),
        ("facet_version", markdown::FACET_VERSION.into()),
    ] {
        require(
            read_metadata(conn, key).ok().as_deref() == Some(value.as_str()),
            "skill_rag_v2_metadata_mismatch",
        )?;
    }
    let expected = V2_SHAPE.as_ref().map_err(Clone::clone)?;
    require(
        &schema_shape(conn)? == expected,
        "skill_rag_v2_schema_mismatch",
    )
}

fn has_v2_projection(conn: &Connection) -> Result<bool> {
    sql(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='chunk_projection')",
        [],
        |r| r.get(0),
    ))
}

fn validated_format(conn: &Connection) -> Result<Format> {
    match read_metadata(conn, "store_version").ok().as_deref() {
        Some(VERSION) => {
            require(
                !has_v2_projection(conn)?,
                "skill_rag_index_version_mismatch",
            )?;
            Ok(Format::V1)
        }
        Some(VERSION_V2) => {
            validate_v2(conn)?;
            Ok(Format::V2)
        }
        _ => Err("skill_rag_index_version_mismatch".into()),
    }
}

// Raw host-owned candidate connections have historically supported an
// unversioned v1 fixture. A marked v2 store must pass its full format check.
pub(crate) fn candidate_format(conn: &Connection) -> Result<Format> {
    if has_v2_projection(conn)? {
        require(
            validated_format(conn)? == Format::V2,
            "skill_rag_index_version_mismatch",
        )?;
        Ok(Format::V2)
    } else if read_metadata(conn, "store_version").ok().as_deref() == Some(VERSION_V2) {
        // A missing v2 projection is corruption, not a v1 fallback.
        Err("skill_rag_v2_schema_mismatch".into())
    } else {
        Ok(Format::V1)
    }
}

fn check_v2(conn: &Connection) -> Result<()> {
    validate_v2(conn)?;
    let missing: i64 = sql(conn.query_row(
        "SELECT count(*) FROM source_chunks c LEFT JOIN chunk_projection p ON p.rowid=c.chunk_row WHERE p.rowid IS NULL",
        [], |r|r.get(0),
    ))?;
    require(missing == 0, "skill_rag_v2_projection_missing")?;
    // With external content, rank=1 also checks the actual indexed tokens
    // against the canonical content view, not merely the FTS shadow tables.
    sql(conn.execute(
        "INSERT INTO chunk_fts(chunk_fts,rank) VALUES ('integrity-check',1)",
        [],
    ))?;
    Ok(())
}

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
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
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
    rebuild_format(db, entries, roots, Format::V1, None)
}

/// Explicitly create or rebuild v2. Never overwrite a v1 or unrelated file.
pub fn rebuild_v2(db: &Path, entries: Vec<Entry>, roots: &[PathBuf]) -> Result<Value> {
    rebuild_format(db, entries, roots, Format::V2, None)
}

/// Reuse only process-owned derived parses. Reverify every input and
/// construct/publish a complete fresh v2 index, never mutate the prior DB.
pub fn rebuild_v2_cached(
    db: &Path,
    entries: Vec<Entry>,
    roots: &[PathBuf],
    cache: &mut RebuildCache,
) -> Result<Value> {
    rebuild_format(db, entries, roots, Format::V2, Some(cache))
}

fn rebuild_format(
    db: &Path,
    entries: Vec<Entry>,
    roots: &[PathBuf],
    format: Format,
    cache: Option<&mut RebuildCache>,
) -> Result<Value> {
    require(entries.len() <= 50_000, "evidence_rag_source_count_limit")?;
    let (dest, replacing) = destination(db, format)?;
    let candidate = build_candidate(&dest)?;
    let mut conn = sql(Connection::open(&candidate))?;
    sql(conn.execute_batch(format.schema()))?;
    let stats = ingest(&mut conn, entries, roots, format, cache)?;
    check(&conn)?;
    if format == Format::V2 {
        check_v2(&conn)?;
    }
    sql(conn.close().map_err(|(_, e)| e))?;
    publish_candidate(candidate, &dest, replacing, format, &stats)
}
fn destination(db: &Path, format: Format) -> Result<(PathBuf, bool)> {
    let dest = target(db)?;
    let replacing = dest.exists();
    if replacing {
        require(
            open(&dest).and_then(|c| validated_format(&c)).ok() == Some(format),
            "skill_rag_refuse_overwrite_non_index",
        )?;
    }
    Ok((dest, replacing))
}
fn build_candidate(dest: &Path) -> Result<tempfile::TempPath> {
    Ok(io(tempfile::Builder::new()
        .prefix(".evidence-build-")
        .tempfile_in(dest.parent().unwrap()))?
    .into_temp_path())
}
fn publish_candidate(
    candidate: tempfile::TempPath,
    dest: &Path,
    replacing: bool,
    format: Format,
    stats: &Stats,
) -> Result<Value> {
    require(!linked(dest)?, "skill_rag_database_path_unsafe")?;
    if replacing {
        require(
            open(dest).and_then(|c| validated_format(&c)).ok() == Some(format),
            "skill_rag_refuse_overwrite_non_index",
        )?;
        candidate.persist(dest).map_err(|e| e.to_string())?;
    } else {
        candidate
            .persist_noclobber(dest)
            .map_err(|e| e.to_string())?;
    }
    let mut result = json!(stats);
    result["status"] = json!("rebuilt");
    result["database"] = json!(display(dest)?);
    Ok(result)
}
fn ingest(
    conn: &mut Connection,
    entries: Vec<Entry>,
    roots: &[PathBuf],
    format: Format,
    mut cache: Option<&mut RebuildCache>,
) -> Result<Stats> {
    let roots = Roots::new(roots)?;
    let tx = sql(conn.transaction())?;
    let mut stats = Stats::default();
    let mut writer = Writer::new(&tx, format)?;
    for entry in entries {
        require(!entry.name.is_empty(), "evidence_rag_owner_required")?;
        let parsed = parse_for_rebuild(&entry.path, entry.sha256.as_deref(), &roots, &mut cache)?;
        writer.insert_source(&parsed, &entry.name, "skill", &mut stats)?;
        stats.skills += 1;
        stats.skipped_references += entry.skipped_references;
        attachments(&mut writer, &entry, &roots, &mut stats, &mut cache)?;
    }
    if format == Format::V2 {
        // The complete external-content projection is now present. Let
        // SQLite tokenize it in one rebuild rather than one INSERT per row.
        sql(tx.execute("INSERT INTO chunk_fts(chunk_fts) VALUES ('rebuild')", []))?;
    }
    drop(writer);
    metadata(&tx, &stats, format)?;
    sql(tx.commit())?;
    Ok(stats)
}
fn parse_for_rebuild(
    path: &Path,
    pin: Option<&str>,
    roots: &Roots,
    cache: &mut Option<&mut RebuildCache>,
) -> Result<markdown::ParsedDocument> {
    match cache.as_deref_mut() {
        Some(cache) => cache.parse(path, pin, roots),
        None => markdown::parse_guarded(path, pin, roots),
    }
}

fn attachments(
    writer: &mut Writer<'_>,
    entry: &Entry,
    roots: &Roots,
    stats: &mut Stats,
    cache: &mut Option<&mut RebuildCache>,
) -> Result<()> {
    if entry.references.is_empty() {
        return Ok(());
    }
    let root = attachment_root(entry)?;
    for path in &entry.references {
        let Some(kind) = attachment_kind(path, &root)? else {
            continue;
        };
        match parse_for_rebuild(path, None, roots, cache) {
            Ok(parsed) => writer.insert_source(&parsed, &entry.name, kind, stats)?,
            Err(e) if e.contains("outside_allowed_roots") => return Err(e),
            Err(_) => stats.skipped_references += 1,
        }
    }
    Ok(())
}
fn attachment_root(entry: &Entry) -> Result<PathBuf> {
    absolute(
        entry
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )
}
fn attachment_kind(path: &Path, root: &Path) -> Result<Option<&'static str>> {
    require(
        !linked(path)? && absolute(path)?.starts_with(root),
        "evidence_rag_reference_outside_source_tree",
    )?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    Ok(match ext.as_str() {
        "py" | "sh" | "ps1" | "dart" | "rs" => Some("script"),
        "md" | "txt" | "json" | "yaml" | "yml" | "toml" => Some("reference"),
        _ => None,
    })
}
fn cached_execute(conn: &Connection, query: &str, params: impl rusqlite::Params) -> Result<usize> {
    sql(sql(conn.prepare_cached(query))?.execute(params))
}
// One statement set per fresh ingest transaction; no per-row statement
// cache lookup/return. The original insertion and relation order is retained.
struct Writer<'a> {
    conn: &'a Connection,
    format: Format,
    source: rusqlite::Statement<'a>,
    chunk: rusqlite::Statement<'a>,
    projection: rusqlite::Statement<'a>,
    facet: rusqlite::Statement<'a>,
    relation: rusqlite::Statement<'a>,
}
fn encoded<T: Serialize + ?Sized>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| format!("skill_rag_internal_serialization: {e}"))
}
impl<'a> Writer<'a> {
    fn new(conn: &'a Connection, format: Format) -> Result<Self> {
        let projection = match format {
            Format::V1 => "INSERT INTO chunk_fts VALUES (?,?,?,?,?,?)",
            Format::V2 => "INSERT INTO chunk_projection VALUES (?,?,?)",
        };
        Ok(Self {
            conn, format,
            source: sql(conn.prepare("INSERT INTO source_documents (skill_name,source_path,kind,source_sha256,source_bytes,description,description_origin,metadata_json) VALUES (?,?,?,?,?,?,?,?)"))?,
            chunk: sql(conn.prepare("INSERT INTO source_chunks (chunk_id,source_id,ordinal,heading_path_json,start_line,end_line,start_char,end_char,start_byte,end_byte,content_sha256,content,facets_json) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)"))?,
            projection: sql(conn.prepare(projection))?,
            facet: sql(conn.prepare("INSERT INTO chunk_facets VALUES (?,?,?)"))?,
            relation: sql(conn.prepare("INSERT OR IGNORE INTO chunk_relations VALUES (?,?,?,?,?)"))?,
        })
    }
    fn insert_source(
        &mut self,
        parsed: &markdown::ParsedDocument,
        owner: &str,
        kind: &str,
        stats: &mut Stats,
    ) -> Result<()> {
        let meta = &parsed.metadata;
        sql(self.source.execute(params![
            owner,
            parsed.path,
            kind,
            parsed.source_sha256,
            parsed.source_bytes as i64,
            meta.description,
            meta.description_origin,
            encoded(meta)?
        ]))?;
        let source_id = self.conn.last_insert_rowid();
        stats.sources += 1;
        let mut previous = None;
        let mut headings = BTreeMap::new();
        for (ordinal, chunk) in parsed.chunks.iter().enumerate() {
            self.insert_chunk(source_id, owner, &meta.description, ordinal, chunk, stats)?;
            self.relations(chunk, &mut previous, &mut headings, stats)?;
        }
        Ok(())
    }
    fn insert_chunk(
        &mut self,
        source: i64,
        owner: &str,
        desc: &str,
        ordinal: usize,
        c: &markdown::Chunk,
        stats: &mut Stats,
    ) -> Result<()> {
        sql(self.chunk.execute(params![
            c.chunk_id,
            source,
            ordinal as i64,
            encoded(&c.heading_path)?,
            c.start_line as i64,
            c.end_line as i64,
            c.start_char as i64,
            c.end_char as i64,
            c.start_byte as i64,
            c.end_byte as i64,
            c.content_sha256,
            c.content,
            encoded(&c.facets)?
        ]))?;
        let mut names = String::new();
        for (name, _) in markdown::FACETS.iter() {
            if c.facets.contains_key(name) {
                if !names.is_empty() {
                    names.push(' ');
                }
                names.push_str(name);
            }
        }
        let heading = c.heading_path.join(" / ");
        match self.format {
            Format::V1 => {
                sql(self
                    .projection
                    .execute(params![c.chunk_id, owner, desc, heading, names, c.content]))?;
            }
            Format::V2 => {
                sql(self.projection.execute(params![
                    self.conn.last_insert_rowid(),
                    heading,
                    names
                ]))?;
            }
        }
        for (name, evidence) in &c.facets {
            sql(self
                .facet
                .execute(params![c.chunk_id, name, encoded(evidence)?]))?;
            stats.facets += 1;
        }
        stats.chunks += 1;
        Ok(())
    }
    fn edge(
        &mut self,
        origin: &str,
        kind: &str,
        to: Option<&str>,
        path: Option<&str>,
        stats: &mut Stats,
    ) -> Result<()> {
        sql(self
            .relation
            .execute(params![origin, kind, to, path, "observed_source_structure"]))?;
        stats.relations += 1;
        Ok(())
    }
    fn relations<'b>(
        &mut self,
        c: &'b markdown::Chunk,
        previous: &mut Option<&'b str>,
        headings: &mut BTreeMap<&'b [String], &'b str>,
        stats: &mut Stats,
    ) -> Result<()> {
        let id = c.chunk_id.as_str();
        let path = c.heading_path.as_slice();
        if let Some(before) = previous {
            self.edge(before, "next_section", Some(id), None, stats)?;
        }
        if path.len() > 1 {
            if let Some(parent) = headings.get(&path[..path.len() - 1]) {
                self.edge(id, "parent_section", Some(parent), None, stats)?;
            }
        }
        headings.entry(path).or_insert(id);
        *previous = Some(id);
        let content = c.content.as_str();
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
                self.edge(id, "declared_reference", None, Some(v), stats)?;
            }
        }
        Ok(())
    }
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
fn metadata(conn: &Connection, stats: &Stats, format: Format) -> Result<()> {
    let values = [
        ("store_version", format.version().to_owned()),
        ("chunk_version", markdown::VERSION.into()),
        ("facet_version", markdown::FACET_VERSION.into()),
        ("schema_sha256", format.schema_pin()),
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
    validated_format(&conn)?;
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
