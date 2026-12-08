use boiled_evidence_core::{execute, sse};
use serde_json::{json, Value};
fn call(op: &str, mut v: Value) -> Result<Value, String> {
    v["op"] = json!(op);
    execute(v)
}
fn frame(v: Value) -> Vec<u8> {
    format!("data: {}\r\n\r\n", v).into_bytes()
}
#[test]
fn sse_replay_preserves_timings_counts_and_delta_privacy() {
    let mut bytes = vec![];
    for row in [
        json!({"type":"response.created","sequence_number":0}),
        json!({"type":"response.output_text.delta","sequence_number":1,"delta":"한글🚀"}),
        json!({"type":"response.output_text.delta","sequence_number":1,"delta":"ignored"}),
        json!({"type":"response.completed","sequence_number":2,"response":{"status":"completed","id":"fixture"}}),
    ] {
        bytes.extend(frame(row));
    }
    bytes.extend(b"data: [DONE]\n\n");
    let r = sse::replay(&bytes, &[0.001, 0.023, 0.025, 0.050, 0.060]).unwrap();
    assert_eq!(r["response"]["id"], "fixture");
    assert_eq!(r["summary"]["first_event_ms"], 1);
    assert_eq!(r["summary"]["first_output_ms"], 23);
    assert_eq!(r["summary"]["elapsed_ms"], 60);
    assert_eq!(r["summary"]["event_count"], 3);
    assert_eq!(r["summary"]["duplicate_sequence_count"], 1);
    assert_eq!(r["summary"]["delta_utf8_bytes"], 10);
    assert_eq!(r["summary"]["delta_count"], 1);
    assert!(!r["summary"].to_string().contains("ignored"));
}
#[test]
fn sse_multiline_and_lazy_done_boundary() {
    let raw=b":comment\nid: x\nretry: 100\n\ndata: {\"type\":\"response.completed\",\ndata: \"response\":{\"status\":\"completed\"}}\n\ndata: [DONE]\n\ninvalid ignored\n";
    assert_eq!(
        sse::replay(raw, &[0.0, 0.1]).unwrap()["summary"]["event_count"],
        1
    );
    assert!(sse::replay(raw, &[0.0, 0.1, 0.2])
        .unwrap_err()
        .contains("extra_clock"));
}
#[test]
fn sse_errors_are_closed_and_redacted() {
    for (raw,reason) in [
        ("data: {","truncated_frame"),
        ("data: invalid\n\n","invalid_json"),
        ("data: []\n\n","invalid_event"),
        ("invalid\n","invalid_line"),
        ("data: {\"type\":\"response.created\"}\n\n","missing_completed"),
        ("data: {\"type\":\"response.incomplete\",\"response\":{\"incomplete_details\":{\"reason\":\"max_output_tokens\"},\"secret\":\"private\"}}\n\n","incomplete_max_output_tokens")
    ]{
        let e=sse::replay(raw.as_bytes(),&[0.0,0.1]).unwrap_err();
        assert!(e.contains(reason),"{e}");
        assert!(!e.contains("private"));
    }
}

#[test]
fn terminal_failures_cannot_be_deduplicated_or_smuggled() {
    for (code, category) in [
        ("rate_limit_exceeded", "rate_limit"),
        ("insufficient_quota", "quota"),
        ("server_error", "provider_server"),
        ("invalid_api_key", "authorization"),
        ("model_not_found", "model_unavailable"),
        ("unsupported_parameter", "invalid_request"),
        ("arbitrary_private_value", "error"),
    ] {
        let mut raw = frame(json!({"type":"response.created","sequence_number":1}));
        raw.extend(frame(
            json!({"type":"error","sequence_number":1,"code":code,"message":"private details"}),
        ));
        raw.extend(frame(json!({"type":"response.completed","sequence_number":2,"response":{"status":"completed"}})));
        assert_eq!(
            sse::replay(&raw, &[0.0, 0.1, 0.2, 0.3]).unwrap_err(),
            format!("responses_sse_terminal_failure:{category}")
        );
    }
    let raw = b"data: {\"type\":\"error\",\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n";
    assert_eq!(
        sse::replay(raw, &[0.0, 0.1]).unwrap_err(),
        "responses_sse_invalid_json"
    );
    let mut raw = frame(json!({"type":"response.completed","response":null}));
    raw.extend(frame(
        json!({"type":"response.completed","response":{"status":"completed"}}),
    ));
    assert_eq!(
        sse::replay(&raw, &[0.0, 0.1, 0.2]).unwrap_err(),
        "responses_sse_invalid_completion"
    );
    let mut raw = frame(json!({"type":"response.created","sequence_number":1}));
    raw.extend(frame(
        json!({"type":"response.completed","sequence_number":1,"response":{"status":"completed"}}),
    ));
    assert_eq!(
        sse::replay(&raw, &[0.0, 0.1, 0.2]).unwrap_err(),
        "responses_sse_duplicate_completion_sequence"
    );
}
#[test]
fn repeated_completion_is_rejected() {
    let mut raw = frame(json!({"type":"response.completed","response":{"status":"completed"}}));
    raw.extend(raw.clone());
    assert!(sse::replay(&raw, &[0.0, 0.1, 0.2])
        .unwrap_err()
        .contains("multiple_completions"));
}
#[test]
fn round_counts_preserve_unknown_and_arbitrary_integer() {
    let large: Value = serde_json::from_str("340282366920938463463374607431768211456").unwrap();
    let usage = json!({"input_tokens":large,"output_tokens":0,
        "input_tokens_details":{"cached_tokens":true,"cache_write_tokens":-1}});
    let row = call(
        "provider_round_usage",
        json!({"usage":usage,"stream":{"event_count":0}}),
    )
    .unwrap();
    assert_eq!(row["input_tokens"], large);
    assert!(row["cached_input_tokens"].is_null());
    assert!(row["cache_write_tokens"].is_null());
    let r = call("provider_round_raw_usage", json!({"rows":[row,row]})).unwrap();
    assert_eq!(
        r["input_tokens"].to_string(),
        "680564733841876926926749214863536422912"
    );
    assert!(r["input_tokens_details"]["cached_tokens"].is_null());
    assert_eq!(r["output_tokens"], 0);
}
#[test]
fn round_summary_reuses_exact_cost_and_cache_contracts() {
    let a = json!({"input_tokens":100,"output_tokens":5,"cached_input_tokens":20,
        "cache_write_tokens":0,"cache_write_30m_tokens":0,"cache_write_12h_tokens":0,
        "reasoning_tokens":2,"stream_event_count":3});
    let b = json!({"input_tokens":300,"output_tokens":10,"cached_input_tokens":0,
        "cache_write_tokens":100,"cache_write_30m_tokens":100,"cache_write_12h_tokens":0,
        "reasoning_tokens":3,"stream_event_count":5});
    let r = call(
        "provider_round_summary",
        json!({"rows":[a,b],"tariff":["1","0.1","1.25","2.5","5"],"ttl":"30m","elapsed_ms":10}),
    )
    .unwrap();
    assert_eq!(r["stream"]["event_count"], 8);
    assert_eq!(r["usage"]["model_calls"], 2);
    assert_eq!(r["usage"]["input_tokens"], 400);
    assert_eq!(
        r["usage"]["cache"]["overall_token_hit_pct"].as_f64(),
        Some(5.0)
    );
    assert_eq!(r["usage"]["estimated_total_usd"].as_f64(), Some(0.000482));
    assert_eq!(r["usage"]["provider_invoice_verified"], false);
}
#[test]
fn cost_batch_preserves_order_and_single_call_results() {
    let rows = json!([{"usage":{"input_tokens":10,"output_tokens":2},"tariff":null,"ttl":"30m","elapsed_ms":1},
        {"usage":{"input_tokens":100,"output_tokens":20,"input_tokens_details":{"cached_tokens":0,"cache_write_tokens":0}},
            "tariff":["1","0.1","1.25","2.5","5"],"ttl":"12h","elapsed_ms":2}]);
    let r = call("provider_cost_batch", json!({"rows":rows})).unwrap();
    for (i, row) in rows.as_array().unwrap().iter().enumerate() {
        assert_eq!(r[i], call("provider_cost_summary", row.clone()).unwrap());
    }
}
