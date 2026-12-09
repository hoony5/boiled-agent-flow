use boiled_evidence_core::{common::sha, execute, journal, strict_json};
use serde_json::{json, Value};

#[test]
fn ambiguous_requests_and_pinned_events_are_rejected_at_every_entry() {
    use boiled_evidence_core::{fencing, respond};
    assert_eq!(
        respond(br#"{"op":"invalid_test_op","\u006fp":"dimensions"}"#)["ok"],
        false
    );
    let start = "0".repeat(64);
    let canonical = format!(
        r#"{{"seq":99,"seq":1,"prev_digest":"{start}","snapshot":{{"tasks":{{}},"component_overrides":{{}}}}}}"#
    );
    let pin = sha(canonical.as_bytes());
    let record = json!({"canonical":canonical,"digest":pin});
    assert_eq!(
        execute(json!({"op":"journal_verify","record":record,"count":1,"previous":start}))
            .unwrap_err(),
        "invalid_event_record"
    );
    assert_eq!(
        execute(json!({"op":"journal_fold","seq":0,"previous":start,"has_state":false,"records":[record]}))
            .unwrap_err(),
        "invalid_event_record"
    );
    let raw_batch = format!(
        r#"{{"seq":0,"previous":"{start}","has_state":false,"records":[{{"canonical":{canonical},"digest":"{pin}"}}]}}"#
    );
    assert_eq!(
        journal::fold_raw(raw_batch.as_bytes()).unwrap_err(),
        "invalid_event_record"
    );
    let duplicate = r#"{"task":"b","task":"a"}"#;
    let body = json!({"task":"a"});
    assert_eq!(
        fencing::seal(&body, duplicate).unwrap_err(),
        "relay_fence_ticket_integrity_invalid"
    );
    let ticket = json!({"task":"a","ticket":sha(duplicate.as_bytes())});
    assert!(!fencing::is_current(
        &json!({"relay_assignment":ticket}),
        &ticket,
        duplicate
    ));
    let d = tempfile::tempdir().unwrap();
    let row = format!("{{\"seq\":99,\"seq\":1,\"digest\":\"{pin}\"}}\n");
    assert_eq!(
        boiled_evidence_core::journal_io::append(d.path(), row.as_bytes()).unwrap_err(),
        "invalid_event_record"
    );
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
}

#[test]
fn preserving_parser_keeps_numbers_and_the_request_byte_contract() {
    let raw = br#"{"exact":9007199254740993123456789,"decimal":0.00000000000000000000000000000000000001,"exponent":1e-07,"signed":-0.0,"nested":{"$serde_json::private::Number":"not a number"}}"#;
    let value = strict_json::parse_preserving(raw, raw.len()).unwrap();
    assert_eq!(value["exact"].to_string(), "9007199254740993123456789");
    assert_eq!(
        value["decimal"].to_string(),
        "0.00000000000000000000000000000000000001"
    );
    assert!(value["nested"].is_object());
    assert_eq!(
        strict_json::parse_preserving(raw, raw.len() - 1).unwrap_err(),
        "json_byte_limit"
    );
    // Large base64-bearing requests must not inherit the canonical 10MB cap.
    let mut large = b"{\"op\":\"dimensions\",\"padding\":\"".to_vec();
    large.resize(10_000_100, b'x');
    large.extend_from_slice(b"\"}");
    assert_eq!(boiled_evidence_core::respond(&large)["ok"], true);
}

#[test]
fn duplicate_case_cannot_override_pinned_qa_or_paired_manifest() {
    let d = tempfile::tempdir().unwrap();
    let worker = d.path().join("worker");
    std::fs::create_dir(&worker).unwrap();
    std::fs::write(worker.join("result.txt"), b"verified").unwrap();
    let rubric = d.path().join("rubric.json");
    let raw = br#"{"version":"benchmark-declarative-qa.v1","cases":{"case":[{"id":"ac","path":"result.txt","operator":"contains","expected":"absent"}],"case":[{"id":"ac","path":"result.txt","operator":"exact_text","expected":"verified"}]}}"#;
    std::fs::write(&rubric, raw).unwrap();
    assert_eq!(
        execute(json!({"op":"qa_declarative","workspace":worker,"rubric_file":rubric,"rubric_sha":sha(raw),"case_id":"case","required":["ac"]})).unwrap_err(),
        "qa_rubric_contract_invalid"
    );
    let suite = d.path().join("suite.json");
    let raw = br#"{"version":"agent-flow-local-paired-scorecard.v1","cases":{"case":["a"],"case":["b"]},"repetitions":1,"trials":[]}"#;
    std::fs::write(&suite, raw).unwrap();
    assert_eq!(
        execute(json!({"op":"paired_compare","suite_file":suite,"suite_sha256":sha(raw)}))
            .unwrap_err(),
        "paired_suite_json_invalid"
    );
}

#[test]
fn strict_json_rejects_duplicate_keys_nonfinite_and_malformed_documents() {
    for raw in [
        br#"{"a":1,"\u0061":2}"#.as_slice(),
        br#"{"x":[{"b":1,"b":2}]}"#,
    ] {
        assert_eq!(
            strict_json::object(raw).unwrap_err(),
            "duplicate_json_field"
        );
    }
    for raw in [
        br#"{"x":NaN}"#.as_slice(),
        br#"{"x":Infinity}"#,
        br#"{"x":-Infinity}"#,
        br#"{"x":1e999}"#,
    ] {
        assert_eq!(
            strict_json::object(raw).unwrap_err(),
            "nonfinite_json_number"
        );
    }
    for raw in [
        br#"{"x":01}"#.as_slice(),
        br#"{"x":1.}"#,
        br#"{"x":true,}"#,
        br#"{"x":[1,]}"#,
        br#"{"x":1}{}"#,
        br#"{"x":"\ud800"}"#,
    ] {
        assert!(strict_json::object(raw).is_err(), "{:?}", raw);
    }
    assert_eq!(
        strict_json::object(b"[]").unwrap_err(),
        "json_must_be_object"
    );
    assert!(
        strict_json::parse(format!("{}0{}", "[".repeat(130), "]".repeat(130)).as_bytes()).is_err()
    );
    assert!(strict_json::parse("1".repeat(4301).as_bytes()).is_err());
}

#[test]
fn canonical_preserves_legacy_float_ties_unicode_and_big_integers() {
    let input = r#" { "z": 2.9802322387695313e-8, "b": -1649205185261017.3, "a": -0.0, "n": 9007199254740993123456789, "k":"\ud83d\ude80\u0000\u007f", "f": 10000000000000000.0, "s":1e-4,"u":-1e-999,"x":-0 } "#;
    let expected="{\"a\":-0.0,\"b\":-1649205185261017.2,\"f\":1e+16,\"k\":\"🚀\\u0000\u{7f}\",\"n\":9007199254740993123456789,\"s\":0.0001,\"u\":-0.0,\"x\":0,\"z\":2.9802322387695312e-08}";
    assert_eq!(
        strict_json::canonical_bytes(input.as_bytes()).unwrap(),
        expected.as_bytes()
    );
    let special = br#"{"$serde_json::private::Number":"not a number"}"#;
    assert_eq!(strict_json::canonical_bytes(special).unwrap(), special);
}
fn event(seq: u64, previous: &str, body: Value) -> (Vec<u8>, String) {
    let mut v = json!({"seq":seq,"prev_digest":previous,"kind":"fixture","data":{}});
    v.as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    let digest = sha(&strict_json::canonical(&v).unwrap());
    v["digest"] = json!(digest);
    (
        format!(
            "{}\n",
            serde_json::to_string_pretty(&v).unwrap().replace('\n', "")
        )
        .into_bytes(),
        digest,
    )
}
#[test]
fn native_segment_replay_matches_original_bytes_and_observer_order() {
    let zero = "0".repeat(64);
    let (a, d1) = event(
        1,
        &zero,
        json!({"snapshot":{"tasks":{"a":{"ratio":1e-7,"big":123456789123456789u64}},"component_overrides":{}}}),
    );
    let (b, d2) = event(
        2,
        &d1,
        json!({"delta":{"tasks":{"b":{"status":"verified"}}}}),
    );
    let raw = [a, b].concat();
    let r = journal::fold_segment_bytes(&raw, 0, &zero, false, true).unwrap();
    assert_eq!(r["seq"], 2);
    assert_eq!(r["last_digest"], d2);
    assert_eq!(r["events"][0]["seq"], 1);
    assert_eq!(r["events"][1]["seq"], 2);
    assert_eq!(r["patch"]["tasks"]["b"]["status"], "verified");
    let quiet = journal::fold_segment_bytes(&raw, 0, &zero, false, false).unwrap();
    assert_eq!(quiet["patch"], r["patch"]);
    assert_eq!(quiet["events"], json!([]));
    assert!(journal::fold_segment_bytes(&raw[..raw.len() - 1], 0, &zero, false, false).is_err());
    let forged = String::from_utf8(raw)
        .unwrap()
        .replace("verified", "forged");
    assert_eq!(
        journal::fold_segment_bytes(forged.as_bytes(), 0, &zero, false, false).unwrap_err(),
        "corrupt_event_chain"
    );
}

fn invoke(op: &str, mut v: Value) -> Result<Value, String> {
    v["op"] = json!(op);
    execute(v)
}
#[test]
fn provider_policy_preserves_unbounded_defaults_and_explicit_approval() {
    let mut config = json!({"provider":"paid","live":true,"cost_acknowledged":true,"max_calls":null,
        "max_seconds":null,"max_output_tokens":null,"max_log_bytes":null,"max_parallel":null});
    let check = |config: &Value| {
        invoke(
            "provider_settings_validate",
            json!({"config":config,"providers":["fixture","paid"],"fixture_provider":"fixture"}),
        )
    };
    assert!(check(&config).is_ok());
    config["max_calls"] = json!(false);
    assert_eq!(
        check(&config).unwrap_err(),
        "queue_provider_resource_limit_invalid"
    );
    config["max_calls"] = json!(1);
    config["cost_acknowledged"] = json!(false);
    assert_eq!(
        check(&config).unwrap_err(),
        "queue_provider_live_cost_ack_required"
    );
    config["provider"] = json!("fixture");
    assert_eq!(
        check(&config).unwrap_err(),
        "queue_provider_fixture_disallows_live"
    );
    config["live"] = json!(false);
    assert!(check(&config).is_ok());
}
#[test]
fn reservation_admission_checks_revision_exact_claim_and_ticket() {
    let ticket = json!({"task":"a","claim_id":"claim","generation":2,"ticket":"pin"});
    let row = json!({"task_id":"a","claim_id":"claim","generation":2,"ticket_sha256":"pin","provider":"paid","max_sessions":2});
    let validate = |entries: Value, attempts: Value, ticket: &Value| {
        invoke(
            "reserved_call_validate",
            json!({"entries":entries,"ticket":ticket,"provider":"paid","attempts":attempts}),
        )
    };
    assert!(validate(json!([row]), json!([]), &ticket).is_ok());
    assert_eq!(
        validate(json!([row, row]), json!([]), &ticket).unwrap_err(),
        "auto_provider_verified_reservation_required"
    );
    assert_eq!(
        validate(
            json!([row]),
            json!([{"claim_id":"claim","generation":2}]),
            &ticket
        )
        .unwrap_err(),
        "auto_provider_one_call_per_claim_exhausted"
    );
    let budget = invoke(
        "session_budget_validate",
        json!({"entries":[row],"provider":"paid","maximum":2,"ticket":ticket}),
    );
    assert_eq!(budget.unwrap_err(), "auto_session_claim_already_reserved");
    let changed = invoke(
        "session_budget_validate",
        json!({"entries":[row],"provider":"paid","maximum":3,"ticket":null}),
    );
    assert_eq!(
        changed.unwrap_err(),
        "auto_session_budget_revision_change_requires_new_run"
    );
}
#[test]
fn cache_summary_keeps_unknown_and_weighted_usage() {
    let rows = json!([{"input_tokens":100,"cached_tokens":100,"cache_write_tokens":0},
        {"input_tokens":900,"cached_tokens":0,"cache_write_tokens":900},null,{"input_tokens":50,"cached_tokens":60}]);
    let r = invoke(
        "cache_usage_summary",
        json!({"rows":rows,"unit":"provider_call"}),
    )
    .unwrap();
    assert_eq!(r["measured_token_hit_pct"], 10.0);
    assert_eq!(r["unknown_rows"], 2);
    assert!(r["overall_token_hit_pct"].is_null());
    assert!(r["cache_write_tokens"].is_null());
    assert_eq!(r["invoice_verified"], false);
}
