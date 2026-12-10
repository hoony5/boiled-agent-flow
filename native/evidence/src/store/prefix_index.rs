//! Process-owned, append-only v2 index. No prior published DB is trusted.
use super::*;

const MAX_INDEX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MIN_INDEX_BYTES: u64 = 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 64 * 1024 * 1024;

struct Source {
    path: PathBuf,
    owner: String,
    canonical: String,
    digest: String,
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
    }
    fn verify(&self, entry: &Entry, roots: &Roots) -> Result<()> {
        require(
            self.path == entry.path && self.owner == entry.name,
            "skill_rag_prefix_changed_rebuild_required",
        )?;
        // Revalidate the current caller pin, current roots and actual file
        // identity. Never authorize reuse from a mutable published database.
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
        require(
            display(&canonical)? == self.canonical && digest == self.digest,
            "skill_rag_prefix_changed_rebuild_required",
        )
    }
}

/// A private, temporary SQLite index with a verified ordered manifest.
/// Only append-only main-source manifests are supported. No API loads a
/// previously published index into this state. Drop discards the private DB.
pub struct VerifiedPrefixIndex {
    conn: Connection,
    _directory: tempfile::TempDir,
    sources: Vec<Source>,
    stats: Stats,
    manifest_bytes: usize,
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
        let page_size: i64 = sql(conn.query_row("PRAGMA page_size", [], |r| r.get(0)))?;
        require(page_size > 0, "skill_rag_prefix_index_budget_invalid")?;
        let pages = max_index_bytes as i64 / page_size;
        let actual: i64 =
            sql(conn.query_row(&format!("PRAGMA max_page_count={pages}"), [], |r| r.get(0)))?;
        require(actual <= pages, "skill_rag_prefix_index_budget_invalid")?;
        sql(conn.execute_batch(SCHEMA_V2))?;
        Ok(Self {
            conn,
            _directory: directory,
            sources: Vec::new(),
            stats: Stats::default(),
            manifest_bytes: 0,
        })
    }

    pub fn source_count(&self) -> usize {
        self.sources.len()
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
        require(entries.len() <= 50_000, "evidence_rag_source_count_limit")?;
        require(
            entries.len() >= self.sources.len(),
            "skill_rag_prefix_changed_rebuild_required",
        )?;
        require(
            entries
                .iter()
                .all(|e| e.references.is_empty() && e.skipped_references == 0),
            "skill_rag_prefix_attachments_require_rebuild",
        )?;
        let (dest, replacing) = destination(db, Format::V2)?;
        let roots = Roots::new(paths)?;
        for (old, entry) in self.sources.iter().zip(&entries) {
            old.verify(entry, &roots)?;
        }
        let tx = sql(self.conn.transaction())?;
        let last: i64 = sql(tx.query_row(
            "SELECT coalesce(max(chunk_row),0) FROM source_chunks",
            [],
            |r| r.get(0),
        ))?;
        let mut stats = self.stats.clone();
        let mut added = Vec::new();
        let mut manifest_bytes = self.manifest_bytes;
        let mut writer = Writer::new(&tx, Format::V2)?;
        for entry in entries.into_iter().skip(self.sources.len()) {
            require(!entry.name.is_empty(), "evidence_rag_owner_required")?;
            let parsed = markdown::parse_guarded(&entry.path, entry.sha256.as_deref(), &roots)?;
            writer.insert_source(&parsed, &entry.name, "skill", &mut stats)?;
            stats.skills += 1;
            let source = Source {
                path: entry.path,
                owner: entry.name,
                canonical: parsed.path,
                digest: parsed.source_sha256,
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
