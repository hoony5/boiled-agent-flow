//! Offline evidence and local QA. No models or arbitrary command execution.
pub mod adaptive;
pub mod artifact;
pub mod cli;
pub mod common;
pub mod dispatch;
pub mod fencing;
pub mod graph;
pub mod journal;
pub mod journal_io;
pub mod lifecycle;
pub mod markdown;
pub mod owned_io;
pub mod paired;
pub mod paired_fixture;
pub mod progress;
pub mod provider_attempt;
pub mod provider_cost;
pub mod provider_policy;
pub mod provider_response;
pub mod provider_rounds;
pub mod qa;
pub mod reports;
pub mod retrieval;
pub mod skill_rank;
pub mod sse;
pub mod store;
pub mod strict_json;
pub mod worker_observation;
pub mod writer_lock;
use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use serde_json::{json, Value};
use std::{
    ffi::{c_char, CString},
    path::{Path, PathBuf},
};
const MAX_INPUT: usize = 64 * 1024 * 1024;
fn roots(v: &Value) -> Result<Vec<PathBuf>> {
    if v.is_null() {
        Ok(vec![])
    } else {
        decode(v.clone())
    }
}
fn strings(v: &Value) -> Result<Vec<String>> {
    if v.is_null() {
        Ok(vec![])
    } else {
        decode(v.clone())
    }
}
fn optional_str(v: &Value) -> Result<Option<&str>> {
    if v.is_null() {
        Ok(None)
    } else {
        v.as_str().map(Some).ok_or("invalid_string".into())
    }
}
fn offset(v: &Value) -> Result<usize> {
    if v.is_null() {
        Ok(0)
    } else {
        v.as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("invalid_offset".into())
    }
}
pub fn execute(mut request: Value) -> Result<Value> {
    let op = request
        .as_object_mut()
        .ok_or("invalid_request")?
        .remove("op")
        .and_then(|v| v.as_str().map(str::to_owned))
        .ok_or("invalid_operation")?;
    let v = &request;
    match op.as_str() {
        "dispatch_priority" => dispatch::priority(&v["tasks"]),
        "dispatch_occupancy" => dispatch::occupancy(arr(v, "rows")?, &strings(&v["actors"])?),
        "adaptive_route" => adaptive::route(v),
        "worker_log_diagnose" => Ok(worker_observation::diagnose(&raw_bytes(v)?)),
        "worker_exit_status" => worker_observation::exit_status(v),
        "dependency_partition" => graph::partition(&v["tasks"]),
        "verification_schedule" => {
            graph::verification_schedule(arr(v, "tasks")?)?;
            Ok(Value::Null)
        }
        "sse_summarize" => sse::replay(
            &raw_bytes(v)?,
            &decode::<Vec<f64>>(v["elapsed_seconds"].clone())?,
        ),
        "provider_round_usage" => Ok(provider_rounds::call_usage(&v["usage"], &v["stream"])),
        "provider_round_raw_usage" => Ok(provider_rounds::raw_usage(arr(v, "rows")?)),
        "provider_round_stream" => Ok(provider_rounds::stream(arr(v, "rows")?)),
        "provider_round_summary" => provider_rounds::summarize(
            arr(v, "rows")?,
            &v["tariff"],
            fields(v, "ttl")?,
            &v["elapsed_ms"],
        ),
        "provider_cost_batch" => provider_rounds::cost_batch(arr(v, "rows")?),
        "provider_model_matches" => Ok(json!(provider_response::matching_model(
            &v["actual"],
            fields(v, "expected")?
        ))),
        "provider_response_completed" => {
            provider_response::completed(&v["status"], &v["actual"], fields(v, "expected")?)?;
            Ok(Value::Null)
        }
        "provider_single_call" => provider_response::single_call(v),
        "provider_artifact_scope" => {
            provider_response::artifact_scope(v)?;
            Ok(Value::Null)
        }
        "provider_advisory_text" => provider_response::advisory_text(
            &v["response"],
            fields(v, "model")?,
            v["output_limit"]
                .as_u64()
                .ok_or("queue_batch_result_text_limit")?,
        ),
        "provider_failure_log" => Ok(provider_response::failure_log(Path::new(fields(
            v, "path",
        )?))),
        "provider_failure_code" => Ok(provider_response::failure_code(arr(v, "rows")?)),
        "provider_cost_summary" => provider_cost::summarize(
            &v["usage"],
            &v["tariff"],
            fields(v, "ttl")?,
            &v["elapsed_ms"],
        ),
        "provider_stage_ready" => {
            provider_attempt::stage_ready(&v["row_status"], &v["queue"], &v["ticket"])?;
            Ok(Value::Null)
        }
        "provider_stage_allowed" => {
            provider_attempt::stage(&v["stage"], &strings(&v["allowed"])?, &v["relay_exit"])
        }
        "provider_attempt_fresh" => {
            provider_attempt::fresh(&v["prior"], &v["current"])?;
            Ok(Value::Null)
        }
        "provider_attempt_pending" => Ok(json!(provider_attempt::pending(
            &v["attempts"],
            &v["generation"]
        )?)),
        "provider_attempt_totals" => provider_attempt::totals(&v["groups"]),
        "provider_call_cap" => {
            provider_attempt::cap(
                v["count"]
                    .as_u64()
                    .ok_or("queue_provider_attempts_invalid")?,
                &v["maximum"],
                "queue_provider_model_call_budget_exhausted",
            )?;
            Ok(Value::Null)
        }
        "provider_parallel_cap" => {
            provider_attempt::cap(
                v["count"]
                    .as_u64()
                    .ok_or("queue_provider_attempts_invalid")?,
                &v["maximum"],
                "queue_provider_parallel_budget_exhausted",
            )?;
            Ok(Value::Null)
        }
        "provider_settings_validate" => {
            provider_policy::settings(
                &v["config"],
                &strings(&v["providers"])?,
                fields(v, "fixture_provider")?,
            )?;
            Ok(Value::Null)
        }
        "session_limits_validate" => {
            provider_policy::session_limits(
                &v["provider"],
                &v["maximum"],
                &strings(&v["providers"])?,
            )?;
            Ok(Value::Null)
        }
        "session_budget_validate" => {
            provider_policy::session_budget(
                arr(v, "entries")?,
                &v["provider"],
                &v["maximum"],
                v.get("ticket").filter(|x| !x.is_null()),
            )?;
            Ok(Value::Null)
        }
        "reserved_call_config" => {
            provider_policy::auto_config(&v["config"], &strings(&v["providers"])?)?;
            Ok(Value::Null)
        }
        "reserved_call_validate" => {
            provider_policy::reserved_call(
                arr(v, "entries")?,
                &v["ticket"],
                &v["provider"],
                arr(v, "attempts")?,
            )?;
            Ok(Value::Null)
        }
        "cache_usage_summary" => Ok(provider_policy::cache_summary(
            arr(v, "rows")?,
            fields(v, "unit")?,
        )),
        "json_canonical" => {
            let raw = strict_json::canonical_bytes(&raw_bytes(v)?)?;
            Ok(json!({"raw_base64":STANDARD.encode(&raw),"sha256":sha(&raw)}))
        }
        "json_strict_object" => strict_json::object(&raw_bytes(v)?),
        "owned_inspect" => Ok(json!(owned_io::inspect(Path::new(fields(v, "path")?))?)),
        "owned_read" => Ok(json!(STANDARD.encode(owned_io::read(
            Path::new(fields(v, "path")?),
            v["maximum"].as_u64().ok_or("owned_read_limit")?
        )?))),
        "owned_create" => Ok(json!(owned_io::create(
            Path::new(fields(v, "path")?),
            &raw_bytes(v)?
        )?)),
        "owned_publish" => {
            owned_io::publish(
                Path::new(fields(v, "path")?),
                decode(v["expected"].clone())?,
                decode(v["pending"].clone())?,
            )?;
            Ok(Value::Null)
        }
        "journal_parts" => Ok(json!(journal_io::parts(
            Path::new(fields(v, "run")?),
            offset(&v["max_segments"])?
        )?)),
        "journal_part_exists" => Ok(json!(journal_io::part_exists(Path::new(fields(
            v, "path"
        )?))?)),
        "journal_rotate" => {
            journal_io::rotate(
                Path::new(fields(v, "run")?),
                v["seq"].as_u64().ok_or("invalid_event_segments")?,
                v["needed"].as_u64().ok_or("invalid_event_segments")?,
                v["segment_bytes"]
                    .as_u64()
                    .ok_or("invalid_event_segments")?,
                offset(&v["max_segments"])?,
            )?;
            Ok(Value::Null)
        }
        "journal_append" => {
            journal_io::append(Path::new(fields(v, "run")?), &raw_bytes(v)?)?;
            Ok(Value::Null)
        }
        "skill_rank" => skill_rank::rank(decode(request)?),
        "metric_project" => progress::metric(&v["metric"], arr(v, "observations")?),
        "metrics_project" => progress::metrics(arr(v, "metrics")?, &v["observations"]),
        "mission_progress" => progress::mission(decode(v["tasks"].clone())?),
        "task_readiness" => Ok(progress::readiness(
            v["enabled"].as_bool().ok_or("invalid_enabled")?,
            decode(v["dependencies"].clone())?,
            decode(v["components"].clone())?,
        )),
        "milestone_rollup" => progress::milestones(decode(v["leaves"].clone())?),
        "dependency_validate" => {
            graph::validate(&v["tasks"])?;
            Ok(Value::Null)
        }
        "fence_new_body" => fencing::new_body(
            &v["queue"],
            &v["task"],
            fields(v, "slot")?,
            &v["inbox"],
            &v["definition"],
            fields(v, "nonce")?,
        ),
        "fence_seal" => fencing::seal(&v["body"], fields(v, "canonical")?),
        "fence_validate" => {
            fencing::validate(&v["queue"], &v["ticket"], fields(v, "canonical")?)?;
            Ok(Value::Null)
        }
        "fence_is_current" => Ok(json!(fencing::is_current(
            &v["queue"],
            &v["ticket"],
            fields(v, "canonical")?
        ))),
        "fence_matches_claim" => Ok(json!(fencing::matches_claim(&v["row"], &v["ticket"]))),
        "fence_has_assignment" => Ok(json!(fencing::has_assignment(&v["row"]))),
        "fence_require_actor" => {
            fencing::require_actor(&v["queue"], &v["actor"])?;
            Ok(Value::Null)
        }
        "journal_verify" => journal::verify(
            decode(v["record"].clone())?,
            v["count"].as_u64().ok_or("corrupt_event_chain")?,
            fields(v, "previous")?,
        ),
        "journal_fold" => journal::fold(decode(request)?),
        "journal_fold_segment" => journal::fold_segment(
            Path::new(fields(v, "path")?),
            v["seq"].as_u64().ok_or("invalid_journal_prefix")?,
            fields(v, "previous")?,
            v["has_state"].as_bool().ok_or("invalid_journal_prefix")?,
            v["observe"].as_bool().ok_or("invalid_observation_flag")?,
        ),
        "task_transition" => Ok(json!(lifecycle::transition(decode(request)?)?)),
        "parse_markdown" => markdown::parse(
            Path::new(fields(v, "path")?),
            optional_str(&v["expected_sha"])?,
            &roots(&v["roots"])?,
        ),
        "classify" => Ok(markdown::classify(
            fields(v, "content")?,
            offset(&v["start_char"])?,
        )),
        "dimensions" => Ok(json!(markdown::dimensions())),
        "terms" => Ok(json!(retrieval::terms(
            fields(v, "query")?,
            &strings(&v["aliases"])?,
            &strings(&v["stopwords"])?
        )?)),
        "word_present" => Ok(json!(retrieval::word_present(
            fields(v, "term")?,
            fields(v, "content")?
        ))),
        "weighted_term" => Ok(json!(retrieval::weighted(
            fields(v, "term")?,
            fields(v, "title")?,
            fields(v, "description")?,
            fields(v, "content")?
        ))),
        "matched_terms" => Ok(json!(retrieval::matched(
            &v["hit"],
            &strings(&v["tokens"])?
        )?)),
        "diversity" => Ok(json!(retrieval::diversity(
            arr(v, "hits")?,
            fields(v, "score_key")?,
            fields(v, "owner_key")?
        )?)),
        "rag_build" => store::rebuild(
            Path::new(fields(v, "db")?),
            decode(v["entries"].clone())?,
            &roots(&v["roots"])?,
        ),
        "rag_build_v2" => store::rebuild_v2(
            Path::new(fields(v, "db")?),
            decode(v["entries"].clone())?,
            &roots(&v["roots"])?,
        ),
        "rag_search" => retrieval::search(decode(request)?),
        "rag_verify" => store::verify(Path::new(fields(v, "db")?), &roots(&v["roots"])?),
        "rag_info" => store::info(Path::new(fields(v, "db")?)),
        "verify_chunk" => retrieval::verify_chunk(&v["hit"], &roots(&v["roots"])?),
        "read_verified" => Ok(json!(STANDARD.encode(source_verified(
            Path::new(fields(v, "path")?),
            fields(v, "sha256")?,
            &roots(&v["roots"])?
        )?))),
        "qa_declarative" => qa::declarative(decode(request)?),
        "qa_report" => reports::evaluate(decode(request)?),
        "paired_compare" => paired::compare(
            Path::new(fields(v, "suite_file")?),
            fields(v, "suite_sha256")?,
        ),
        "paired_fixture_create" => Ok(json!(display(&paired_fixture::create(Path::new(
            fields(v, "out")?
        ))?)?)),
        "paired_fixture" => paired_fixture::run(Path::new(fields(v, "out")?)),
        "artifact_receipt" => {
            artifact::read(Path::new(fields(v, "run")?), fields(v, "relative")?, false)
        }
        "artifact_read" => {
            artifact::read(Path::new(fields(v, "run")?), fields(v, "relative")?, true)
        }
        "qa_ids" => {
            qa::ids(&strings(&v["required"])?)?;
            Ok(Value::Null)
        }
        "qa_read" => {
            let max = v["maximum"].as_u64().ok_or("invalid_read_limit")?;
            require((1..=10_000_000).contains(&max), "invalid_read_limit")?;
            Ok(json!(
                STANDARD.encode(qa::file(Path::new(fields(v, "path")?), max)?)
            ))
        }
        "qa_counts" => reports::report_counts(
            &STANDARD
                .decode(fields(v, "raw_base64")?)
                .map_err(|_| "invalid_report_encoding")?,
            fields(v, "fmt")?,
        ),
        _ => Err("invalid_operation".into()),
    }
}
pub fn respond(input: &[u8]) -> Value {
    let result = std::panic::catch_unwind(|| {
        require(input.len() <= MAX_INPUT, "request_too_large")?;
        let value = strict_json::parse_preserving(input, MAX_INPUT)
            .map_err(|e| format!("invalid_json: {e}"))?;
        execute(value)
    });
    match result {
        Ok(Ok(value)) => json!({"ok":true,"result":value}),
        Ok(Err(reason)) => json!({"ok":false,"error":reason}),
        Err(_) => json!({"ok":false,"error":"internal_native_error"}),
    }
}
fn raw_bytes(v: &Value) -> Result<Vec<u8>> {
    STANDARD
        .decode(fields(v, "raw_base64")?)
        .map_err(|_| "invalid_byte_encoding".into())
}
/// # Safety
/// Input points to len readable bytes. Release the response with evidence_free.
#[no_mangle]
pub unsafe extern "C" fn evidence_lock_request(input: *const u8, len: usize) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        require(!input.is_null() && len <= MAX_INPUT, "invalid_input_buffer")?;
        let v = strict_json::parse_preserving(
            unsafe { std::slice::from_raw_parts(input, len) },
            MAX_INPUT,
        )
        .map_err(|_| "invalid_lock_request")?;
        writer_lock::request(v)
    });
    let reply = match result {
        Ok(Ok(v)) => json!({"ok":true,"result":v}),
        Ok(Err(e)) => json!({"ok":false,"error":e}),
        Err(_) => json!({"ok":false,"error":"internal_native_error"}),
    };
    CString::new(reply.to_string())
        .expect("JSON has no literal NUL")
        .into_raw()
}
fn owned_read_request(v: &Value) -> Result<Vec<u8>> {
    let strict = v.get("strict_json").is_some();
    require(!strict || v["strict_json"] == true, "invalid_read_request")?;
    if v.get("run").is_some() || v.get("relative").is_some() {
        require(
            v.get("path").is_none() && v.get("maximum").is_none(),
            "invalid_read_request",
        )?;
        return artifact::read_prefixed(
            Path::new(fields(v, "run")?),
            fields(v, "relative")?,
            v.get("expected"),
            strict,
            1,
        );
    }
    require(v.get("expected").is_none(), "invalid_read_request")?;
    let raw = owned_io::read_prefixed(
        Path::new(fields(v, "path")?),
        v["maximum"].as_u64().ok_or("owned_read_limit")?,
        1,
    )?;
    if strict {
        strict_json::object(&raw[1..])?;
    }
    Ok(raw)
}

/// # Safety
/// Input points to len readable bytes and output_len to a writable usize.
/// Output begins with byte 0 (data) or 1 (UTF-8 error). Free with evidence_buffer_free.
/// A Run/relative request returns the artifact SHA prefix and original bytes.
#[no_mangle]
pub unsafe extern "C" fn evidence_owned_read(
    input: *const u8,
    len: usize,
    output_len: *mut usize,
) -> *mut u8 {
    if output_len.is_null() {
        return std::ptr::null_mut();
    }
    let result = std::panic::catch_unwind(|| {
        require(!input.is_null() && len <= MAX_INPUT, "invalid_input_buffer")?;
        let v = strict_json::parse_preserving(
            unsafe { std::slice::from_raw_parts(input, len) },
            MAX_INPUT,
        )
        .map_err(|_| "invalid_read_request")?;
        owned_read_request(&v)
    });
    let bytes = match result {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => error_buffer(&e),
        Err(_) => error_buffer("internal_native_error"),
    };
    let bytes = bytes.into_boxed_slice();
    unsafe {
        *output_len = bytes.len();
    }
    Box::into_raw(bytes) as *mut u8
}

fn error_buffer(error: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(error.len() + 1);
    bytes.push(1);
    bytes.extend_from_slice(error.as_bytes());
    bytes
}
/// # Safety
/// ptr and len identify an outstanding buffer returned by evidence_owned_read.
#[no_mangle]
pub unsafe extern "C" fn evidence_buffer_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) });
    }
}
#[no_mangle]
pub extern "C" fn evidence_abi_version() -> u32 {
    1
}
/// # Safety
/// The input is len readable bytes. Free the returned pointer with evidence_free.
#[no_mangle]
pub unsafe extern "C" fn evidence_run(input: *const u8, len: usize) -> *mut c_char {
    let reply = if input.is_null() || len > MAX_INPUT {
        json!({"ok":false,"error":"invalid_input_buffer"})
    } else {
        respond(unsafe { std::slice::from_raw_parts(input, len) })
    };
    CString::new(reply.to_string())
        .expect("JSON has no literal NUL")
        .into_raw()
}
/// # Safety
/// The input is len readable bytes containing a raw journal batch JSON object.
/// Each record contains a canonical JSON value (not an escaped string).
/// Release the returned pointer exactly once with evidence_free.
#[no_mangle]
pub unsafe extern "C" fn evidence_journal_fold(input: *const u8, len: usize) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        require(!input.is_null() && len <= MAX_INPUT, "invalid_input_buffer")?;
        journal::fold_raw(unsafe { std::slice::from_raw_parts(input, len) })
    });
    let reply = match result {
        Ok(Ok(value)) => json!({"ok":true,"result":value}),
        Ok(Err(reason)) => json!({"ok":false,"error":reason}),
        Err(_) => json!({"ok":false,"error":"internal_native_error"}),
    };
    CString::new(reply.to_string())
        .expect("JSON has no literal NUL")
        .into_raw()
}
/// # Safety
/// ptr is null or an outstanding pointer from evidence_run. Free exactly once.
#[no_mangle]
pub unsafe extern "C" fn evidence_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}
/// # Safety
/// Input points to len readable log bytes, retained until return. Unlike the
/// JSON request API, this borrowed byte span has no implicit log size cap.
/// The host checks ownership and its configured resource limits first.
/// Free returned JSON with evidence_free.
#[no_mangle]
pub unsafe extern "C" fn evidence_worker_log(input: *const u8, len: usize) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        require(
            !input.is_null() && len <= isize::MAX as usize,
            "invalid_input_buffer",
        )?;
        Ok::<Value, String>(worker_observation::diagnose(unsafe {
            std::slice::from_raw_parts(input, len)
        }))
    });
    let reply = match result {
        Ok(Ok(v)) => json!({"ok":true,"result":v}),
        Ok(Err(e)) => json!({"ok":false,"error":e}),
        Err(_) => json!({"ok":false,"error":"internal_native_error"}),
    };
    CString::new(reply.to_string())
        .expect("JSON has no literal NUL")
        .into_raw()
}
