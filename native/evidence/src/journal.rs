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
fn retain_or_take(value: &mut Value, retain: bool) -> Value {
    if retain {
        value.clone()
    } else {
        std::mem::take(value)
    }
}
fn merge(out: &mut Value, delta: &mut Value, retain: bool) -> Result<()> {
    require(delta_ok(delta), "invalid_event_delta")?;
    let tasks = out["tasks"].as_object_mut().ok_or("invalid_event_delta")?;
    let source = delta["tasks"].as_object_mut().unwrap();
    if retain {
        tasks.extend(source.clone());
    } else {
        tasks.extend(std::mem::take(source));
    }
    if let Some(value) = delta.get_mut("component_overrides") {
        out["component_overrides"] = retain_or_take(value, retain);
    }
    Ok(())
}
fn apply_event(
    patch: &mut Value,
    e: &mut Value,
    has: &mut bool,
    snapshot: &mut bool,
    retain: bool,
) -> Result<()> {
    if let Some(value) = e.get_mut("snapshot") {
        require(snapshot_ok(value), "invalid_event_snapshot")?;
        *patch = retain_or_take(value, retain);
        *snapshot = true;
        *has = true;
    } else {
        require(*has, "invalid_event_delta")?;
        let delta = e.get_mut("delta").ok_or("invalid_event_delta")?;
        merge(patch, delta, retain)?;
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
        let mut e = event(canonical, digest, seq, previous)?;
        apply_event(&mut patch, &mut e, &mut has, &mut snapshot, false)?;
        previous = digest;
    }
    let mut result = json!({"seq":seq,"last_digest":previous,"has_state":has,"snapshot":snapshot});
    result["patch"] = patch;
    Ok(result)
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
    use std::io::{BufRead, BufReader};
    owned_io::read_guarded_stream(path, journal_io::LEGACY_LIMIT, |reader| {
        let mut reader = BufReader::new(reader);
        let mut fold = SegmentFold::new(seq, previous, has, observe);
        let mut line = Vec::new();
        loop {
            line.clear();
            let n = io(reader.read_until(b'\n', &mut line))?;
            if n == 0 {
                break;
            }
            fold.line(&line)?;
        }
        Ok(fold.finish())
    })
    .map_err(|e| {
        if e == "owned_file_changed" {
            "state_out_of_sync_use_repair".to_owned()
        } else {
            "invalid_event_journal".to_owned()
        }
    })?
}

pub fn fold_segment_bytes(
    raw: &[u8],
    seq: u64,
    previous: &str,
    has: bool,
    observe: bool,
) -> Result<Value> {
    prefix(seq, previous, has)?;
    require(
        raw.len() as u64 <= journal_io::LEGACY_LIMIT,
        "invalid_event_journal",
    )?;
    let mut fold = SegmentFold::new(seq, previous, has, observe);
    for line in raw.split_inclusive(|b| *b == b'\n') {
        fold.line(line)?;
    }
    Ok(fold.finish())
}
struct SegmentFold {
    seq: u64,
    previous: String,
    has: bool,
    snapshot: bool,
    patch: Value,
    events: Vec<Value>,
    observe: bool,
}
impl SegmentFold {
    fn new(seq: u64, previous: &str, has: bool, observe: bool) -> Self {
        Self {
            seq,
            previous: previous.to_owned(),
            has,
            snapshot: false,
            patch: json!({"tasks":{}}),
            events: Vec::new(),
            observe,
        }
    }
    fn line(&mut self, line: &[u8]) -> Result<()> {
        require(line.last() == Some(&b'\n'), "invalid_event_record")?;
        self.seq = self.seq.checked_add(1).ok_or("corrupt_event_chain")?;
        let mut event = strict_json::object(line).map_err(|_| "invalid_event_record")?;
        let digest = match event.as_object_mut().unwrap().remove("digest") {
            Some(Value::String(s)) => s,
            _ => return Err("corrupt_event_chain".into()),
        };
        check_event(&event, self.seq, &self.previous)?;
        require(
            digest_ok(&digest) && strict_json::canonical_sha256(&event)? == digest,
            "corrupt_event_chain",
        )?;
        apply_event(
            &mut self.patch,
            &mut event,
            &mut self.has,
            &mut self.snapshot,
            self.observe,
        )?;
        if self.observe {
            event["digest"] = json!(digest);
            self.events.push(event);
        }
        self.previous = digest;
        Ok(())
    }
    fn finish(self) -> Value {
        let mut result = json!({"seq":self.seq,"last_digest":self.previous,"has_state":self.has,"snapshot":self.snapshot});
        result["patch"] = self.patch;
        result["events"] = Value::Array(self.events);
        result
    }
}
