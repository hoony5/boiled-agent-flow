use boiled_evidence_core::{common::sha, execute};
use serde_json::{json, Value};
fn call(op: &str, mut v: Value) -> Result<Value, String> {
    v["op"] = json!(op);
    execute(v)
}
#[test]
fn single_call_rejects_wrong_model_name_multiple_calls_and_missing_low_echo() {
    let mut v = json!({"status":"completed","model":"model-v1","expected_model":"model","tool":"write",
        "calls":[{"name":"write","call_id":"id"}],"requested_effort":"low","actual_effort":"low"});
    assert_eq!(call("provider_single_call", v.clone()).unwrap(), sha(b"id"));
    v["actual_effort"] = json!("high");
    assert_eq!(
        call("provider_single_call", v.clone()).unwrap_err(),
        "queue_provider_responses_low_effort_echo_required"
    );
    v["actual_effort"] = json!("low");
    v["model"] = json!("modelother");
    assert!(call("provider_single_call", v.clone())
        .unwrap_err()
        .contains("model_mismatch"));
    v["model"] = json!("model");
    v["calls"] = json!([{"name":"write","call_id":"id"},{"name":"write","call_id":"again"}]);
    assert!(call("provider_single_call", v)
        .unwrap_err()
        .contains("tool_call_invalid"));
}
#[test]
fn artifact_scope_requires_exact_fields_and_typed_content() {
    let mut v = json!({"stage":"@stage","path":"@stage","keys":["path","content"],"args_object":true,
        "typed":false,"content_string":true,"content_object":false,"content_nonempty":true});
    assert!(call("provider_artifact_scope", v.clone()).is_ok());
    v["path"] = json!("../other");
    assert!(call("provider_artifact_scope", v.clone())
        .unwrap_err()
        .contains("scope_invalid"));
    v["path"] = json!("@stage");
    v["content_nonempty"] = json!(false);
    assert!(call("provider_artifact_scope", v.clone())
        .unwrap_err()
        .contains("artifact_limit"));
    v["typed"] = json!(true);
    assert!(call("provider_artifact_scope", v.clone())
        .unwrap_err()
        .contains("object_artifact_required"));
    v["content_object"] = json!(true);
    assert!(call("provider_artifact_scope", v).is_ok());
}
#[test]
fn advisory_ignores_reasoning_but_never_accepts_tools() {
    let mut r = json!({"status":"completed","model":"m-2026","output":[{"type":"reasoning","text":"not returned"},
        {"type":"message","content":[{"type":"output_text","text":"한"},{"type":"output_text","text":"a"}]}]});
    let req = |r: &Value, limit: u64| json!({"response":r,"model":"m","output_limit":limit});
    assert_eq!(call("provider_advisory_text", req(&r, 4)).unwrap(), "한a");
    assert!(call("provider_advisory_text", req(&r, 3))
        .unwrap_err()
        .contains("text_limit"));
    r["output"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"function_call"}));
    assert!(call("provider_advisory_text", req(&r, 4))
        .unwrap_err()
        .contains("non_advisory"));
}
#[test]
fn failure_code_never_returns_raw_error_or_old_failure() {
    let rows = json!([{"type":"error","message":"usage limit"},{"type":"item.completed","item":{"type":"error","message":"secret-123 unauthorized"}},{"type":"thread.started"}]);
    let r = call("provider_failure_code", json!({"rows":rows})).unwrap();
    assert_eq!(r, "provider_authentication_failed");
    assert_eq!(
        call(
            "provider_failure_code",
            json!({"rows":[{"type":"error","message":"secret"}]})
        )
        .unwrap(),
        "provider_execution_error"
    );
}
fn usage(input: u64, output: u64, read: u64, write: u64) -> Value {
    json!({"input_tokens":input,"output_tokens":output,
        "input_tokens_details":{"cached_tokens":read,"cache_write_tokens":write},
        "output_tokens_details":{"reasoning_tokens":100}})
}
fn cost(u: Value, tariff: Value, ttl: &str) -> Value {
    call(
        "provider_cost_summary",
        json!({"usage":u,"tariff":tariff,"ttl":ttl,"elapsed_ms":12}),
    )
    .unwrap()
}
#[test]
fn decimal_cost_exact_ties_cache_buckets_and_missing_usage() {
    let rates = json!(["0.10", "0.01", "0.125", "0.25", "0.50"]);
    let r = cost(usage(2972, 800, 0, 2700), rates.clone(), "30m");
    assert_eq!(r["estimated_input_usd"].as_f64(), Some(0.0003647));
    assert_eq!(r["estimated_output_usd"].as_f64(), Some(0.0004));
    assert_eq!(r["reasoning_tokens"], 100);
    assert_eq!(
        cost(usage(100, 1, 80, 30), rates.clone(), "30m")["estimate_status"],
        "NOT_VERIFIED"
    );
    assert_eq!(
        cost(usage(100, 1, 0, 20), rates.clone(), "mixed")["estimate_status"],
        "CACHE_TTL_UNKNOWN"
    );
    assert!(cost(usage(100, 1, 0, 0), Value::Null, "30m")["estimated_total_usd"].is_null());
    let tie = json!(["0.005", "0.005", "0.005", "0.005", "0.005"]);
    assert_eq!(
        cost(usage(1, 0, 0, 0), tie.clone(), "30m")["estimated_total_usd"].as_f64(),
        Some(0.0)
    );
    assert_eq!(
        cost(usage(3, 0, 0, 0), tie, "30m")["estimated_total_usd"].as_f64(),
        Some(0.00000002)
    );
    assert!(call(
        "provider_cost_summary",
        json!({"usage":{},"tariff":["NaN","0","0","0","0"],"ttl":"30m","elapsed_ms":0})
    )
    .is_err());
}
#[test]
fn attempt_guards_enforce_review_generation_and_capacity() {
    let rows = json!([{"status":"accepted","generation":1},{"status":"prepared_unverified","generation":2}]);
    assert_eq!(
        call(
            "provider_attempt_pending",
            json!({"attempts":rows,"generation":1})
        )
        .unwrap(),
        false
    );
    assert_eq!(
        call(
            "provider_attempt_pending",
            json!({"attempts":rows,"generation":2})
        )
        .unwrap(),
        true
    );
    assert_eq!(
        call("provider_attempt_totals", json!({"groups":[rows,[]]})).unwrap(),
        json!({"total":2,"active":1})
    );
    assert!(call("provider_call_cap", json!({"count":2,"maximum":2}))
        .unwrap_err()
        .contains("budget_exhausted"));
    assert!(call("provider_parallel_cap", json!({"count":1,"maximum":null})).is_ok());
    assert!(call("provider_stage_ready",json!({"row_status":"running","queue":{"status":"claimed","actor":"old"},"ticket":{"actor":"new"}})).unwrap_err().contains("actor_mismatch"));
    assert!(call(
        "provider_stage_allowed",
        json!({"stage":"qa","allowed":["execute"],"relay_exit":false})
    )
    .unwrap_err()
    .contains("independent_qa"));
    assert!(call(
        "provider_attempt_fresh",
        json!({"prior":[{"id":"old","workspace":"same"}],"current":{"id":"new","workspace":"same"}})
    )
    .unwrap_err()
    .contains("reused_model_session"));
}
