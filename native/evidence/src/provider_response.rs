//! Pure provider-result contracts. No credentials, network, writes, or ACKs.
use crate::{common::*, provider_policy};
use serde_json::{json, Value};

pub fn matching_model(actual: &Value, expected: &str) -> bool {
    actual.as_str().is_some_and(|s| {
        s == expected
            || s.strip_prefix(expected)
                .is_some_and(|rest| rest.starts_with('-'))
    })
}
pub fn completed(status: &Value, actual: &Value, expected: &str) -> Result<()> {
    require(
        status == "completed" && matching_model(actual, expected),
        "queue_provider_responses_incomplete_or_model_mismatch",
    )
}
pub fn single_call(v: &Value) -> Result<Value> {
    if v["requested_effort"] == "low" {
        require(
            v["actual_effort"] == "low",
            "queue_provider_responses_low_effort_echo_required",
        )?;
    }
    completed(&v["status"], &v["model"], fields(v, "expected_model")?)?;
    let calls = arr(v, "calls")?;
    require(
        calls.len() == 1,
        "queue_provider_responses_tool_call_invalid",
    )?;
    let call = &calls[0];
    require(
        call["name"] == v["tool"] && call["call_id"].as_str().is_some_and(|s| !s.is_empty()),
        "queue_provider_responses_tool_call_invalid",
    )?;
    Ok(json!(sha(call["call_id"].as_str().unwrap().as_bytes())))
}
pub fn artifact_scope(v: &Value) -> Result<()> {
    if v["typed"] == true {
        require(
            v["args_object"] == true && v["content_object"] == true,
            "queue_provider_responses_object_artifact_required",
        )?;
    }
    require(
        v["args_object"] == true,
        "queue_provider_responses_tool_scope_invalid",
    )?;
    let keys = arr(v, "keys")?;
    require(
        keys.len() == 2
            && keys.iter().any(|k| k == "path")
            && keys.iter().any(|k| k == "content")
            && v["path"].is_string()
            && v["path"] == v["stage"]
            && (v["typed"] == true || v["content_string"] == true),
        "queue_provider_responses_tool_scope_invalid",
    )?;
    require(
        v["typed"] == true || v["content_nonempty"] == true,
        "queue_provider_responses_artifact_limit",
    )
}
pub fn advisory_text(response: &Value, expected: &str, limit: u64) -> Result<Value> {
    require(
        response["status"] == "completed",
        "queue_batch_result_not_completed",
    )?;
    require(
        matching_model(&response["model"], expected),
        "queue_batch_result_model_mismatch",
    )?;
    let items = response["output"]
        .as_array()
        .ok_or("queue_batch_result_invalid_output")?;
    let mut text = String::new();
    for item in items {
        require(item.is_object(), "queue_batch_non_advisory_response")?;
        if item["type"] == "reasoning" {
            continue;
        }
        require(
            item["type"] == "message",
            "queue_batch_non_advisory_response",
        )?;
        let parts = item["content"]
            .as_array()
            .ok_or("queue_batch_result_invalid_output")?;
        for part in parts {
            require(
                part["type"] == "output_text",
                "queue_batch_non_advisory_response",
            )?;
            let value = part["text"]
                .as_str()
                .ok_or("queue_batch_result_invalid_text")?;
            require(
                (text.len() as u64)
                    .checked_add(value.len() as u64)
                    .is_some_and(|n| n <= limit),
                "queue_batch_result_text_limit",
            )?;
            text.push_str(value);
        }
    }
    require(!text.trim().is_empty(), "queue_batch_result_text_limit")?;
    Ok(json!(text))
}
fn error_kind(v: &Value) -> bool {
    matches!(
        v["type"].as_str(),
        Some("error" | "turn.failed" | "thread.failed" | "item.failed")
    ) || (v["type"] == "item.completed" && v["item"]["type"] == "error")
}
fn message(v: &Value) -> String {
    for x in [&v["message"], &v["error"], &v["item"]["message"]] {
        if provider_policy::truthy(x) {
            return x
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| x.to_string());
        }
    }
    String::new()
}
pub fn failure_code(rows: &[Value]) -> Value {
    let patterns = [
        ("usage limit", "provider_usage_limit"),
        ("rate limit", "provider_rate_limited"),
        ("401", "provider_authentication_failed"),
        ("unauthorized", "provider_authentication_failed"),
        ("quota", "provider_quota_exceeded"),
        ("model not found", "provider_model_unavailable"),
    ];
    for row in rows.iter().rev() {
        if !error_kind(row) {
            continue;
        }
        let text = message(row).to_lowercase();
        return json!(patterns
            .iter()
            .find(|(k, _)| text.contains(k))
            .map_or("provider_execution_error", |(_, v)| *v));
    }
    json!("provider_nonzero_exit")
}
pub fn failure_log(path: &std::path::Path) -> Value {
    let Ok(raw) = crate::owned_io::read(path, 1_000_000) else {
        return json!("provider_log_unavailable");
    };
    let rows: Vec<_> = String::from_utf8_lossy(&raw)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect();
    failure_code(&rows)
}
