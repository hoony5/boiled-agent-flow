//! A checkpoint is derived data. Only a separately trusted receipt pin
//! authorizes reuse; the published index and its metadata are not authority.
use super::*;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

const MAX_RECEIPT_BYTES: usize = 128 * 1024 * 1024;
const VERSION: &str = "verified-prefix-checkpoint.v1";
const VERSION_GROUPS: &str = "verified-prefix-checkpoint.v2";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    version: String,
    producer_sha256: String,
    schema_sha256: String,
    chunk_version: String,
    facet_version: String,
    database_bytes: u64,
    database_sha256: String,
    sources: Vec<Source>,
    stats: Stats,
}

/// An independently trusted receipt digest and exact producer build pin
/// must come from the host's trusted state, not the checkpoint directory.
pub struct PinnedCheckpoint<'a> {
    pub database: &'a Path,
    pub receipt: &'a [u8],
    pub receipt_sha256: &'a str,
    pub producer_sha256: &'a str,
}

// Stream into an optional private destination. The digest is over exactly
// those bytes, not a later re-open of the external path.
fn copy_digest(path: &Path, mut out: impl Write, maximum: u64) -> Result<(u64, String)> {
    let before = crate::owned_io::inspect(path)?.ok_or("skill_rag_checkpoint_unsafe")?;
    let mut file = io(fs::File::open(path))?;
    let meta = io(file.metadata())?;
    let id = identity(&file)?;
    require(
        meta.is_file() && id.links == 1 && meta.len() <= maximum,
        "skill_rag_checkpoint_size_or_identity",
    )?;
    let mut buffer = [0u8; 64 * 1024];
    let mut count = 0u64;
    let mut digest = Sha256::new();
    loop {
        let n = io(file.read(&mut buffer))?;
        if n == 0 {
            break;
        }
        count += n as u64;
        require(count <= maximum, "skill_rag_checkpoint_size_or_identity")?;
        digest.update(&buffer[..n]);
        io(out.write_all(&buffer[..n]))?;
    }
    require(
        count == meta.len()
            && io(file.metadata())?.len() == count
            && identity(&file)? == id
            && crate::owned_io::inspect(path)? == Some(before),
        "skill_rag_checkpoint_changed",
    )?;
    Ok((count, format!("{:x}", digest.finalize())))
}

impl VerifiedPrefixIndex {
    /// Export a complete private backup to a new path and return its
    /// receipt bytes. The host must separately authenticate/persist the
    /// receipt digest and exact producer build identity. No overwrite.
    pub fn checkpoint(&self, path: &Path, producer_sha256: &str) -> Result<Vec<u8>> {
        require(
            digest_ok(producer_sha256),
            "skill_rag_checkpoint_producer_invalid",
        )?;
        require(
            validated_format(&self.conn)? == Format::V2,
            "skill_rag_checkpoint_format",
        )?;
        let dest = target(path)?;
        require(!dest.exists(), "skill_rag_checkpoint_exists")?;
        let candidate = build_candidate(&dest)?;
        sql(self
            .conn
            .backup(rusqlite::MAIN_DB, &candidate, rusqlite::backup::NO_PROGRESS))?;
        let (database_bytes, database_sha256) =
            copy_digest(&candidate, std::io::sink(), self.max_index_bytes)?;
        // Avoid cloning the retained manifest simply to encode a receipt.
        #[derive(Serialize)]
        struct BorrowedReceipt<'a> {
            version: &'static str,
            producer_sha256: &'a str,
            schema_sha256: String,
            chunk_version: &'static str,
            facet_version: &'static str,
            database_bytes: u64,
            database_sha256: String,
            sources: &'a [Source],
            stats: &'a Stats,
        }
        let receipt = serde_json::to_vec(&BorrowedReceipt {
            version: if self.sources.iter().any(|s| !s.attachments.is_empty()) {
                VERSION_GROUPS
            } else {
                VERSION
            },
            producer_sha256,
            schema_sha256: Format::V2.schema_pin(),
            chunk_version: markdown::VERSION,
            facet_version: markdown::FACET_VERSION,
            database_bytes,
            database_sha256,
            sources: &self.sources,
            stats: &self.stats,
        })
        .map_err(|_| "skill_rag_checkpoint_receipt_invalid")?;
        require(
            receipt.len() <= MAX_RECEIPT_BYTES,
            "skill_rag_checkpoint_receipt_limit",
        )?;
        io(fs::OpenOptions::new().write(true).open(&candidate))?
            .sync_all()
            .map_err(|e| e.to_string())?;
        candidate
            .persist_noclobber(&dest)
            .map_err(|e| e.to_string())?;
        Ok(receipt)
    }

    /// Restore only an authenticated, exact producer checkpoint. Verify
    /// receipt bytes first, then copy and hash the DB before SQLite opens
    /// it, then validate every current source and all integrity contracts.
    /// No destination/public DB is modified during restore.
    pub fn restore_pinned(
        pin: PinnedCheckpoint<'_>,
        max_index_bytes: u64,
        entries: Vec<Entry>,
        paths: &[PathBuf],
    ) -> Result<Self> {
        require(
            (MIN_INDEX_BYTES..=MAX_INDEX_BYTES).contains(&max_index_bytes),
            "skill_rag_prefix_index_budget_invalid",
        )?;
        require(
            pin.receipt.len() <= MAX_RECEIPT_BYTES
                && digest_ok(pin.receipt_sha256)
                && sha(pin.receipt) == pin.receipt_sha256,
            "skill_rag_checkpoint_receipt_drift",
        )?;
        let receipt: Receipt = serde_json::from_slice(pin.receipt)
            .map_err(|_| "skill_rag_checkpoint_receipt_invalid")?;
        require(
            (receipt.version == VERSION_GROUPS
                || (receipt.version == VERSION
                    && receipt.sources.iter().all(|s| s.attachments.is_empty())))
                && digest_ok(pin.producer_sha256)
                && receipt.producer_sha256 == pin.producer_sha256
                && receipt.schema_sha256 == Format::V2.schema_pin()
                && receipt.chunk_version == markdown::VERSION
                && receipt.facet_version == markdown::FACET_VERSION,
            "skill_rag_checkpoint_producer_or_format_drift",
        )?;
        require(
            receipt.database_bytes <= max_index_bytes && digest_ok(&receipt.database_sha256),
            "skill_rag_checkpoint_size_or_identity",
        )?;
        require(
            document_count(&entries).is_some_and(|n| n <= 50_000)
                && entries.len() == receipt.sources.len()
                && entries.iter().all(|e| e.skipped_references == 0),
            "skill_rag_checkpoint_manifest_mismatch",
        )?;
        let roots = Roots::new(paths)?;
        let mut manifest_bytes = 0usize;
        let mut last_row = 0;
        let mut source_count = 0u64;
        for (i, (source, entry)) in receipt.sources.iter().zip(&entries).enumerate() {
            manifest_bytes = manifest_bytes.saturating_add(source.payload_bytes());
            source_count = source_count.saturating_add(1 + source.attachments.len() as u64);
            require(
                manifest_bytes <= MAX_MANIFEST_BYTES
                    && source.last_row >= last_row
                    && source.cumulative.skills == i as u64 + 1
                    && source.cumulative.sources == source_count
                    && source.cumulative.skipped_references == 0
                    && source.cumulative.chunks == source.last_row as u64
                    && digest_ok(&source.digest)
                    && source.attachments.iter().all(|r| digest_ok(&r.digest)),
                "skill_rag_checkpoint_manifest_mismatch",
            )?;
            require(
                source.matches(entry, &roots)?,
                "skill_rag_checkpoint_manifest_mismatch",
            )?;
            last_row = source.last_row;
        }
        let expected_stats = receipt
            .sources
            .last()
            .map_or_else(Stats::default, |s| s.cumulative.clone());
        require(
            expected_stats == receipt.stats,
            "skill_rag_checkpoint_manifest_mismatch",
        )?;

        let directory = io(tempfile::Builder::new()
            .prefix(".evidence-prefix-restore-")
            .tempdir())?;
        let private = directory.path().join("private.sqlite3");
        let mut out = io(fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&private))?;
        let (bytes, digest) = copy_digest(pin.database, &mut out, max_index_bytes)?;
        require(
            bytes == receipt.database_bytes && digest == receipt.database_sha256,
            "skill_rag_checkpoint_database_drift",
        )?;
        drop(out);
        // This connection opens only the authenticated private copy.
        let conn = sql(Connection::open(&private))?;
        sql(conn.execute_batch("PRAGMA foreign_keys=ON"))?;
        page_budget(&conn, max_index_bytes)?;
        require(
            validated_format(&conn)? == Format::V2,
            "skill_rag_checkpoint_format",
        )?;
        check(&conn)?;
        check_v2(&conn)?;
        require(
            read_metadata(&conn, "build_stats")? == spaced(&json!(receipt.stats)),
            "skill_rag_checkpoint_manifest_mismatch",
        )?;
        {
            let mut stmt=sql(conn.prepare("SELECT id,skill_name,source_path,source_sha256,kind FROM source_documents ORDER BY id"))?;
            let mut rows = sql(stmt.query([]))?;
            let mut chunk_boundary = sql(conn.prepare(
                "SELECT coalesce(max(chunk_row),?) FROM source_chunks WHERE source_id=?",
            ))?;
            let mut last = 0i64;
            let mut expected_id = 0i64;
            for source in &receipt.sources {
                for (path, digest, kind) in
                    std::iter::once((source.canonical.as_str(), source.digest.as_str(), "skill"))
                        .chain(
                            source.attachments.iter().map(|r| {
                                (r.canonical.as_str(), r.digest.as_str(), r.kind.as_str())
                            }),
                        )
                {
                    expected_id += 1;
                    let row = sql(rows.next())?.ok_or("skill_rag_checkpoint_manifest_mismatch")?;
                    let id: i64 = sql(row.get(0))?;
                    let owner: String = sql(row.get(1))?;
                    let actual_path: String = sql(row.get(2))?;
                    let actual_digest: String = sql(row.get(3))?;
                    let actual_kind: String = sql(row.get(4))?;
                    require(
                        id == expected_id
                            && owner == source.owner
                            && actual_path == path
                            && actual_digest == digest
                            && actual_kind == kind,
                        "skill_rag_checkpoint_manifest_mismatch",
                    )?;
                    last = sql(chunk_boundary.query_row(params![last, id], |r| r.get(0)))?;
                }
                require(
                    last == source.last_row,
                    "skill_rag_checkpoint_manifest_mismatch",
                )?;
            }
            require(
                sql(rows.next())?.is_none(),
                "skill_rag_checkpoint_manifest_mismatch",
            )?;
        }
        Ok(Self {
            conn,
            _directory: directory,
            sources: receipt.sources,
            stats: receipt.stats,
            manifest_bytes,
            max_index_bytes,
        })
    }
}
