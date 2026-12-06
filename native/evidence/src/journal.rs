//! Verify and fold bounded batches of legacy canonical event bytes.
use crate::common::*;
use serde::Deserialize;
use serde_json::{json, Value};
const START: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const MAX_RECORD: usize = 5_000_000;
const MAX_BATCH: usize = 8_000_000;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub canonical: String,
    pub digest: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub seq: u64,
    pub previous: String,
    pub has_state: bool,
    pub records: Vec<Record>,
}
fn event(canonical: &str, digest: &str, seq: u64, previous: &str) -> Result<Value> {
    require(
        canonical.len() <= MAX_RECORD && digest_ok(digest) && sha(canonical.as_bytes()) == digest,
        "corrupt_event_chain",
    )?;
    let e: Value = serde_json::from_str(canonical).map_err(|_| "invalid_event_record")?;
    require(
        e.is_object()
            && e.get("digest").is_none()
            && e["seq"].as_u64() == Some(seq)
            && e["prev_digest"] == previous,
        "corrupt_event_chain",
    )?;
    Ok(e)
}
pub fn verify(record: Record, count: u64, previous: &str) -> Result<Value> {
    require(count > 0 && digest_ok(previous), "corrupt_event_chain")?;
    event(&record.canonical, &record.digest, count, previous)?;
    Ok(json!(record.digest))
}
fn delta_ok(d: &Value) -> bool {
    d.as_object().is_some_and(|m| {
        m.keys()
            .all(|k| matches!(k.as_str(), "tasks" | "component_overrides"))
    }) && d["tasks"].is_object()
}
fn snapshot_ok(s: &Value) -> bool {
    s.is_object() && s["tasks"].is_object() && s["component_overrides"].is_object()
}
fn merge(out: &mut Value, delta: &Value) -> Result<()> {
    require(delta_ok(delta), "invalid_event_delta")?;
    let tasks = out["tasks"].as_object_mut().ok_or("invalid_event_delta")?;
    tasks.extend(delta["tasks"].as_object().unwrap().clone());
    if let Some(value) = delta.get("component_overrides") {
        out["component_overrides"] = value.clone();
    }
    Ok(())
}
pub fn fold(batch: Batch) -> Result<Value> {
    fold_records(
        batch.seq,
        &batch.previous,
        batch.has_state,
        batch
            .records
            .iter()
            .map(|r| (r.canonical.as_str(), r.digest.as_str())),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRecord<'a> {
    #[serde(borrow)]
    canonical: &'a serde_json::value::RawValue,
    digest: &'a str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBatch<'a> {
    seq: u64,
    previous: &'a str,
    has_state: bool,
    #[serde(borrow)]
    records: Vec<RawRecord<'a>>,
}

pub fn fold_raw(input: &[u8]) -> Result<Value> {
    let batch: RawBatch =
        serde_json::from_slice(input).map_err(|e| format!("invalid_journal_batch: {e}"))?;
    fold_records(
        batch.seq,
        batch.previous,
        batch.has_state,
        batch.records.iter().map(|r| (r.canonical.get(), r.digest)),
    )
}

fn fold_records<'a>(
    mut seq: u64,
    mut previous: &'a str,
    mut has: bool,
    records: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<Value> {
    require(
        digest_ok(previous) && ((seq == 0 && previous == START && !has) || (seq > 0 && has)),
        "invalid_journal_prefix",
    )?;
    let mut size = 0usize;
    let mut snapshot = false;
    let mut patch = json!({"tasks":{}});
    for (index, (canonical, digest)) in records.into_iter().enumerate() {
        size = size
            .checked_add(canonical.len())
            .ok_or("journal_batch_limit")?;
        require(index < 128 && size <= MAX_BATCH, "journal_batch_limit")?;
        seq = seq.checked_add(1).ok_or("corrupt_event_chain")?;
        let e = event(canonical, digest, seq, previous)?;
        if let Some(value) = e.get("snapshot") {
            require(snapshot_ok(value), "invalid_event_snapshot")?;
            patch = value.clone();
            snapshot = true;
            has = true;
        } else {
            require(has, "invalid_event_delta")?;
            merge(&mut patch, &e["delta"])?;
        }
        previous = digest;
    }
    Ok(json!({"seq":seq,"last_digest":previous,"has_state":has,"snapshot":snapshot,"patch":patch}))
}
