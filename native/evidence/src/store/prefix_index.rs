//! Process-owned v2 index with verified ordered-prefix reuse.
use super::*;
mod checkpoint;
pub use checkpoint::PinnedCheckpoint;

const MAX_INDEX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MIN_INDEX_BYTES: u64 = 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 64 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attachment {
    path: PathBuf,
    canonical: String,
    digest: String,
    kind: String,
}
impl Attachment {
    fn payload_bytes(&self) -> usize {
        self.path
            .as_os_str()
            .as_encoded_bytes()
            .len()
            .saturating_add(self.canonical.len())
            .saturating_add(self.digest.len())
            .saturating_add(self.kind.len())
    }
    fn matches(&self, path: &Path, root: &Path, roots: &Roots) -> Result<bool> {
        if self.path != path {
            return Ok(false);
        }
        let kind = attachment_kind(path, root)?.ok_or("skill_rag_prefix_unsupported_attachment")?;
        let (canonical, raw) = source_guarded(path, None, roots, "skill_rag_source_sha_drift")?;
        Ok(self.kind == kind && display(&canonical)? == self.canonical && sha(&raw) == self.digest)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    path: PathBuf,
    owner: String,
    canonical: String,
    digest: String,
    cumulative: Stats,
    last_row: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<Attachment>,
}
impl Source {
    fn payload_bytes(&self) -> usize {
        self.path
            .as_os_str()
            .as_encoded_bytes()
            .len()
            .saturating_add(self.owner.len())
            .saturating_add(self.canonical.len())
            .saturating_add(self.digest.len())
            .saturating_add(
                self.attachments
                    .iter()
                    .map(Attachment::payload_bytes)
                    .fold(0usize, usize::saturating_add),
            )
    }
    fn matches(&self, entry: &Entry, roots: &Roots) -> Result<bool> {
        if self.path != entry.path
            || self.owner != entry.name
            || self.attachments.len() != entry.references.len()
        {
            return Ok(false);
        }
        // A changed source is eligible for suffix replacement only when its
        // current caller pin is valid. Do not hide a failed guarded read.
        let (canonical, raw) = source_guarded(
            &entry.path,
            entry.sha256.as_deref(),
            roots,
            "skill_rag_source_sha_drift",
        )?;
        let digest = entry
            .sha256
            .as_deref()
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| sha(&raw));
        if display(&canonical)? != self.canonical || digest != self.digest {
            return Ok(false);
        }
        if !self.attachments.is_empty() {
            let root = attachment_root(entry)?;
            for (attachment, path) in self.attachments.iter().zip(&entry.references) {
                if !attachment.matches(path, &root, roots)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

/// A private, temporary SQLite index with a verified ordered manifest.
/// Main-source and opt-in valid attachment-group manifests. No API loads a
/// previously published index into this state. Drop discards the private DB.
pub struct VerifiedPrefixIndex {
    conn: Connection,
    _directory: tempfile::TempDir,
    sources: Vec<Source>,
    stats: Stats,
    manifest_bytes: usize,
    max_index_bytes: u64,
}
impl VerifiedPrefixIndex {
    /// Bound SQLite database pages (not journal, backup or total process
    /// memory/disk usage). The private manifest has a separate payload cap.
    pub fn new(max_index_bytes: u64) -> Result<Self> {
        require(
            (MIN_INDEX_BYTES..=MAX_INDEX_BYTES).contains(&max_index_bytes),
            "skill_rag_prefix_index_budget_invalid",
        )?;
        let directory = io(tempfile::Builder::new()
            .prefix(".evidence-prefix-")
            .tempdir())?;
        let conn = sql(Connection::open(directory.path().join("private.sqlite3")))?;
        page_budget(&conn, max_index_bytes)?;
        sql(conn.execute_batch(SCHEMA_V2))?;
        Ok(Self {
            conn,
            _directory: directory,
            sources: Vec::new(),
            stats: Stats::default(),
            manifest_bytes: 0,
            max_index_bytes,
        })
    }

    pub fn source_count(&self) -> usize {
        self.sources.len()
    }

    /// SQLite page accounting for the process-owned index only.
    /// Does not include external copies, journal files or heap allocations.
    pub fn storage(&self) -> Result<Value> {
        let read = |name: &str| -> Result<u64> {
            let n: i64 = sql(self
                .conn
                .query_row(&format!("PRAGMA {name}"), [], |r| r.get(0)))?;
            u64::try_from(n).map_err(|_| "skill_rag_prefix_page_accounting".into())
        };
        let size = read("page_size")?;
        let pages = read("page_count")?;
        let free = read("freelist_count")?;
        require(
            size > 0 && free <= pages,
            "skill_rag_prefix_page_accounting",
        )?;
        Ok(
            json!({"page_size":size,"page_count":pages,"free_pages":free,
            "database_bytes":pages*size,"free_bytes":free*size}),
        )
    }

    /// Explicit maintenance of the private, previously verified index.
    /// The complete source manifest is freshly checked before maintenance.
    /// VACUUM preserves the explicit INTEGER PRIMARY KEY chunk rowids.
    /// The caller must provide temporary disk headroom; max_index_bytes is
    /// not a limit on SQLite's transient files. No public index is imported.
    pub fn compact_and_publish(
        &mut self,
        db: &Path,
        entries: Vec<Entry>,
        paths: &[PathBuf],
    ) -> Result<Value> {
        require(
            entries.len() == self.sources.len()
                && entries.iter().all(|e| e.skipped_references == 0),
            "skill_rag_prefix_changed_rebuild_required",
        )?;
        let (dest, replacing) = destination(db, Format::V2)?;
        let roots = Roots::new(paths)?;
        for (source, entry) in self.sources.iter().zip(&entries) {
            require(
                source.matches(entry, &roots)?,
                "skill_rag_prefix_changed_rebuild_required",
            )?;
        }
        require(
            validated_format(&self.conn)? == Format::V2,
            "skill_rag_checkpoint_format",
        )?;
        let before = self.storage()?;
        // FTS merge removes obsolete postings from prior suffix replacements.
        // These operations do not change logical rows, rowids or source pins.
        sql(self
            .conn
            .execute("INSERT INTO chunk_fts(chunk_fts) VALUES ('optimize')", []))?;
        sql(self.conn.execute_batch("VACUUM"))?;
        page_budget(&self.conn, self.max_index_bytes)?;
        check(&self.conn)?;
        check_v2(&self.conn)?;
        let after = self.storage()?;
        let candidate = build_candidate(&dest)?;
        sql(self
            .conn
            .backup(rusqlite::MAIN_DB, &candidate, rusqlite::backup::NO_PROGRESS))?;
        let receipt = publish_candidate(candidate, &dest, replacing, Format::V2, &self.stats)?;
        Ok(json!({"before":before,"after":after,"receipt":receipt}))
    }

    /// Verify every old source, append only new rows and FTS entries, then
    /// publish a complete checked SQLite backup using the normal atomic
    /// publication path. A changed/reordered/deleted prefix or attachments
    /// requires a fresh rebuild. A failed publication may leave the
    /// private committed prefix advanced; retry with the same manifest.
    pub fn append_and_publish(
        &mut self,
        db: &Path,
        entries: Vec<Entry>,
        paths: &[PathBuf],
    ) -> Result<Value> {
        self.update(db, entries, paths, false, false)
    }

    /// Reuse the longest verified identical prefix and transactionally
    /// replace the remaining suffix. Supports modifications, deletions,
    /// insertions and reorderings; rowids match a fresh ordered v2 build.
    /// Attachments still require the ordinary builder. If publication fails
    /// after private commit, retry the same complete manifest.
    pub fn replace_suffix_and_publish(
        &mut self,
        db: &Path,
        entries: Vec<Entry>,
        paths: &[PathBuf],
    ) -> Result<Value> {
        self.update(db, entries, paths, true, false)
    }

    /// Replace the suffix of complete main-source/attachment groups.
    /// Each reference must have a supported type, be readable and within
    /// the main source tree and allowed roots. Unlike ordinary rebuild,
    /// this opt-in contract rejects skipped or unparseable attachments.
    pub fn replace_manifest_and_publish(
        &mut self,
        db: &Path,
        entries: Vec<Entry>,
        paths: &[PathBuf],
    ) -> Result<Value> {
        self.update(db, entries, paths, true, true)
    }

    fn update(
        &mut self,
        db: &Path,
        entries: Vec<Entry>,
        paths: &[PathBuf],
        replace_suffix: bool,
        allow_attachments: bool,
    ) -> Result<Value> {
        require(
            document_count(&entries).is_some_and(|n| n <= 50_000),
            "evidence_rag_source_count_limit",
        )?;
        require(
            replace_suffix || entries.len() >= self.sources.len(),
            "skill_rag_prefix_changed_rebuild_required",
        )?;
        require(
            entries.iter().all(|e| {
                e.skipped_references == 0 && (allow_attachments || e.references.is_empty())
            }) && (allow_attachments || self.sources.iter().all(|s| s.attachments.is_empty())),
            "skill_rag_prefix_attachments_require_rebuild",
        )?;
        let (dest, replacing) = destination(db, Format::V2)?;
        let roots = Roots::new(paths)?;
        let mut prefix = 0usize;
        for (old, entry) in self.sources.iter().zip(&entries) {
            if !old.matches(entry, &roots)? {
                require(replace_suffix, "skill_rag_prefix_changed_rebuild_required")?;
                break;
            }
            prefix += 1;
        }
        // With no reusable source there is no benefit in deleting every
        // existing FTS posting. Build a fresh private instance instead.
        if replace_suffix && prefix == 0 && !self.sources.is_empty() {
            let mut fresh = Self::new(self.max_index_bytes)?;
            let result = fresh.update(db, entries, paths, false, allow_attachments)?;
            *self = fresh;
            return Ok(result);
        }
        let tx = sql(self.conn.transaction())?;
        let checkpoint = self.sources[..prefix].last();
        let last = checkpoint.map_or(0, |s| s.last_row);
        let mut stats = checkpoint.map_or_else(Stats::default, |s| s.cumulative.clone());
        let mut added = Vec::new();
        let mut manifest_bytes = self.manifest_bytes
            - self.sources[prefix..]
                .iter()
                .map(Source::payload_bytes)
                .sum::<usize>();
        if prefix < self.sources.len() {
            // External-content FTS deletion must use the old indexed
            // values before canonical rows disappear. Delete dependents
            // before their referenced chunks/documents.
            sql(tx.execute("INSERT INTO chunk_fts(chunk_fts,rowid,chunk_id,skill_name,description,heading,facets,content)
                SELECT 'delete',rowid,chunk_id,skill_name,description,heading,facets,content
                FROM chunk_fts_content_view WHERE rowid>?",[last]))?;
            for statement in [
                "DELETE FROM chunk_relations WHERE from_chunk IN (SELECT chunk_id FROM source_chunks WHERE chunk_row>?)",
                "DELETE FROM chunk_facets WHERE chunk_id IN (SELECT chunk_id FROM source_chunks WHERE chunk_row>?)",
                "DELETE FROM chunk_projection WHERE rowid>?",
                "DELETE FROM source_chunks WHERE chunk_row>?",
            ]{sql(tx.execute(statement,[last]))?;}
            sql(tx.execute(
                "DELETE FROM source_documents WHERE id>?",
                [stats.sources as i64],
            ))?;
        }
        let mut writer = Writer::new(&tx, Format::V2)?;
        for entry in entries.into_iter().skip(prefix) {
            require(!entry.name.is_empty(), "evidence_rag_owner_required")?;
            let parsed = markdown::parse_guarded(&entry.path, entry.sha256.as_deref(), &roots)?;
            writer.insert_source(&parsed, &entry.name, "skill", &mut stats)?;
            stats.skills += 1;
            let mut attachments = Vec::new();
            if !entry.references.is_empty() {
                let root = attachment_root(&entry)?;
                for path in &entry.references {
                    let kind = attachment_kind(path, &root)?
                        .ok_or("skill_rag_prefix_unsupported_attachment")?;
                    let parsed = markdown::parse_guarded(path, None, &roots)?;
                    writer.insert_source(&parsed, &entry.name, kind, &mut stats)?;
                    attachments.push(Attachment {
                        path: path.clone(),
                        canonical: parsed.path,
                        digest: parsed.source_sha256,
                        kind: kind.to_owned(),
                    });
                }
            }
            let source = Source {
                path: entry.path,
                owner: entry.name,
                canonical: parsed.path,
                digest: parsed.source_sha256,
                cumulative: stats.clone(),
                last_row: sql(tx.query_row(
                    "SELECT coalesce(max(chunk_row),0) FROM source_chunks",
                    [],
                    |r| r.get(0),
                ))?,
                attachments,
            };
            manifest_bytes = manifest_bytes.saturating_add(source.payload_bytes());
            require(
                manifest_bytes <= MAX_MANIFEST_BYTES,
                "skill_rag_prefix_manifest_budget",
            )?;
            added.push(source);
        }
        drop(writer);
        // Existing rows, rowids and FTS tokens are untouched. For a fresh
        // ordered rebuild the new rows receive exactly the same IDs.
        sql(tx.execute(
            "INSERT INTO chunk_fts(rowid,chunk_id,skill_name,description,heading,facets,content)
            SELECT rowid,chunk_id,skill_name,description,heading,facets,content
            FROM chunk_fts_content_view WHERE rowid>? ORDER BY rowid",
            [last],
        ))?;
        sql(tx.execute("DELETE FROM index_metadata", []))?;
        metadata(&tx, &stats, Format::V2)?;
        check(&tx)?;
        check_v2(&tx)?;
        sql(tx.commit())?;
        self.sources.truncate(prefix);
        self.sources.extend(added);
        self.stats = stats;
        self.manifest_bytes = manifest_bytes;

        // The source of this backup is the process-owned connection,
        // not the destination file. A partial backup is never published.
        let candidate = build_candidate(&dest)?;
        sql(self
            .conn
            .backup(rusqlite::MAIN_DB, &candidate, rusqlite::backup::NO_PROGRESS))?;
        publish_candidate(candidate, &dest, replacing, Format::V2, &self.stats)
    }
}

fn page_budget(conn: &Connection, max_index_bytes: u64) -> Result<()> {
    require(
        (MIN_INDEX_BYTES..=MAX_INDEX_BYTES).contains(&max_index_bytes),
        "skill_rag_prefix_index_budget_invalid",
    )?;
    let page_size: i64 = sql(conn.query_row("PRAGMA page_size", [], |r| r.get(0)))?;
    require(page_size > 0, "skill_rag_prefix_index_budget_invalid")?;
    let pages = max_index_bytes as i64 / page_size;
    let actual: i64 =
        sql(conn.query_row(&format!("PRAGMA max_page_count={pages}"), [], |r| r.get(0)))?;
    require(actual <= pages, "skill_rag_prefix_index_budget_invalid")
}

fn document_count(entries: &[Entry]) -> Option<usize> {
    entries.iter().try_fold(entries.len(), |count, entry| {
        count.checked_add(entry.references.len())
    })
}
