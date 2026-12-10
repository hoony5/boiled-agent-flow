//! Bounded process-local derived parse cache for long-lived Rust hosts.
use super::*;
use std::ffi::{OsStr, OsString};

const MAX_ENTRIES: usize = 50_000;
const MAX_PAYLOAD_BYTES: usize = 64 * 1024 * 1024;

struct Cached {
    canonical: Box<str>,
    digest: Box<str>,
    encoded: Box<[u8]>,
    charge: usize,
}

/// Exact retained payload accounting; allocator/map overhead and the
/// current working entry are separate. All cached bytes are private and
/// produced by this process, never loaded from a caller-controlled cache.
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
pub struct CacheReport {
    pub hits: u64,
    pub misses: u64,
    pub not_retained: u64,
    pub retained_entries: usize,
    pub retained_payload_bytes: usize,
}

pub struct RebuildCache {
    max_entries: usize,
    max_bytes: usize,
    rows: BTreeMap<Box<OsStr>, Cached>,
    report: CacheReport,
}
impl RebuildCache {
    pub fn new(max_entries: usize, max_payload_bytes: usize) -> Result<Self> {
        require(
            max_entries <= MAX_ENTRIES && max_payload_bytes <= MAX_PAYLOAD_BYTES,
            "skill_rag_rebuild_cache_budget_invalid",
        )?;
        Ok(Self {
            max_entries,
            max_bytes: max_payload_bytes,
            rows: BTreeMap::new(),
            report: CacheReport::default(),
        })
    }
    pub fn report(&self) -> CacheReport {
        self.report
    }
    pub fn clear(&mut self) {
        self.rows.clear();
        self.report = CacheReport::default();
    }
    fn remove(&mut self, path: &OsStr) {
        if let Some(row) = self.rows.remove(path) {
            self.report.retained_payload_bytes -= row.charge;
            self.report.retained_entries -= 1;
        }
    }
    pub(super) fn parse(
        &mut self,
        path: &Path,
        pin: Option<&str>,
        roots: &Roots,
    ) -> Result<markdown::ParsedDocument> {
        // Every hit and miss uses one freshly guarded file snapshot. A
        // nonempty caller pin was already hashed/checked by source_guarded.
        let (canonical, raw) = source_guarded(path, pin, roots, "skill_rag_source_sha_drift")?;
        let digest = pin
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| sha(&raw));
        let canonical_name = display(&canonical);
        let key = path.as_os_str();
        if let Some(cached) = self.rows.get(key) {
            if canonical_name
                .as_ref()
                .is_ok_and(|name| cached.canonical.as_ref() == name.as_str())
                && cached.digest.as_ref() == digest
            {
                // No deserialize from any external or prior-index input.
                let parsed = serde_json::from_slice(&cached.encoded)
                    .map_err(|_| "skill_rag_internal_cache_decode")?;
                self.report.hits = self.report.hits.saturating_add(1);
                return Ok(parsed);
            }
        }
        self.remove(key);
        self.report.misses = self.report.misses.saturating_add(1);
        let parsed = markdown::parse_snapshot(path, &raw, &canonical, &digest)?;
        let canonical = canonical_name?;
        if self.rows.len() < self.max_entries && self.report.retained_payload_bytes < self.max_bytes
        {
            let encoded =
                serde_json::to_vec(&parsed).map_err(|_| "skill_rag_internal_cache_encode")?;
            let charge = key
                .as_encoded_bytes()
                .len()
                .saturating_add(canonical.len())
                .saturating_add(digest.len())
                .saturating_add(encoded.len());
            if charge <= self.max_bytes - self.report.retained_payload_bytes {
                let row = Cached {
                    canonical: canonical.into_boxed_str(),
                    digest: digest.into_boxed_str(),
                    encoded: encoded.into_boxed_slice(),
                    charge,
                };
                let owned: OsString = key.to_owned();
                self.rows.insert(owned.into_boxed_os_str(), row);
                self.report.retained_entries += 1;
                self.report.retained_payload_bytes += charge;
                return Ok(parsed);
            }
        }
        // Keep the admitted subset rather than thrashing on a corpus
        // larger than the cache. A host may explicitly clear between sets.
        self.report.not_retained = self.report.not_retained.saturating_add(1);
        Ok(parsed)
    }
}
