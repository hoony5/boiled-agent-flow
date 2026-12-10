//! Verify and fold bounded batches of legacy canonical event bytes.
use crate::{common::*, journal_io, owned_io, strict_json};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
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
    let e = strict_json::parse_preserving(canonical.as_bytes(), MAX_RECORD)
        .map_err(|_| "invalid_event_record")?;
    check_event(&e, seq, previous)?;
    Ok(e)
}
fn check_event(e: &Value, seq: u64, previous: &str) -> Result<()> {
    require(
        e.is_object()
            && e.get("digest").is_none()
            && e["seq"].as_u64() == Some(seq)
            && e["prev_digest"] == previous,
        "corrupt_event_chain",
    )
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
fn apply_event(patch: &mut Value, e: &Value, has: &mut bool, snapshot: &mut bool) -> Result<()> {
    if let Some(value) = e.get("snapshot") {
        require(snapshot_ok(value), "invalid_event_snapshot")?;
        *patch = value.clone();
        *snapshot = true;
        *has = true;
    } else {
        require(*has, "invalid_event_delta")?;
        merge(patch, &e["delta"])?;
    }
    Ok(())
}
fn prefix(seq: u64, previous: &str, has: bool) -> Result<()> {
    require(
        digest_ok(previous) && ((seq == 0 && previous == START && !has) || (seq > 0 && has)),
        "invalid_journal_prefix",
    )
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
    prefix(seq, previous, has)?;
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
        apply_event(&mut patch, &e, &mut has, &mut snapshot)?;
        previous = digest;
    }
    Ok(json!({"seq":seq,"last_digest":previous,"has_state":has,"snapshot":snapshot,"patch":patch}))
}

/// Parse, canonicalize, verify and fold an entire bounded segment.
/// Observer delivery happens only after all records in the segment verify.
pub fn fold_segment(
    path: &Path,
    seq: u64,
    previous: &str,
    has: bool,
    observe: bool,
) -> Result<Value> {
    prefix(seq, previous, has)?;
    let raw = owned_io::read(path, journal_io::LEGACY_LIMIT).map_err(|e| {
        if e == "owned_file_changed" {
            "state_out_of_sync_use_repair".to_owned()
        } else {
            "invalid_event_journal".to_owned()
        }
    })?;
    fold_segment_bytes(&raw, seq, previous, has, observe)
}

pub fn fold_segment_bytes(
    raw: &[u8],
    mut seq: u64,
    previous: &str,
    mut has: bool,
    observe: bool,
) -> Result<Value> {
    prefix(seq, previous, has)?;
    require(
        raw.len() as u64 <= journal_io::LEGACY_LIMIT,
        "invalid_event_journal",
    )?;
    let mut previous = previous.to_owned();
    let mut snapshot = false;
    let mut patch = json!({"tasks":{}});
    let mut events = Vec::new();
    for line in raw.split_inclusive(|b| *b == b'\n') {
        require(line.last() == Some(&b'\n'), "invalid_event_record")?;
        seq = seq.checked_add(1).ok_or("corrupt_event_chain")?;
        let mut event = strict_json::object(line).map_err(|_| "invalid_event_record")?;
        let digest = event
            .as_object_mut()
            .unwrap()
            .remove("digest")
            .and_then(|v| v.as_str().map(str::to_owned))
            .ok_or("corrupt_event_chain")?;
        check_event(&event, seq, &previous)?;
        require(
            digest_ok(&digest) && strict_json::canonical_sha256(&event)? == digest,
            "corrupt_event_chain",
        )?;
        apply_event(&mut patch, &event, &mut has, &mut snapshot)?;
        if observe {
            event["digest"] = json!(digest);
            events.push(event);
        }
        previous = digest;
    }
    Ok(
        json!({"seq":seq,"last_digest":previous,"has_state":has,"snapshot":snapshot,"patch":patch,"events":events}),
    )
}
