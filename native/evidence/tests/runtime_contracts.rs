use boiled_evidence_core::{common::sha, execute};
use serde_json::{json, Value};
const START: &str = "0000000000000000000000000000000000000000000000000000000000000000";
fn invoke(op: &str, mut request: Value) -> Value {
    request["op"] = json!(op);
    execute(request).unwrap()
}
#[test]
fn graph_deep_chain_and_back_edge() {
    let mut graph = serde_json::Map::new();
    for i in 0..5000 {
        graph.insert(
            format!("t{i}"),
            json!({"depends_on":if i==0{vec![]}else{vec![format!("t{}",i-1)]}}),
        );
    }
    assert!(execute(json!({"op":"dependency_validate","tasks":graph})).is_ok());
    graph["t0"]["depends_on"] = json!(["t4999"]);
    assert!(execute(json!({"op":"dependency_validate","tasks":graph}))
        .unwrap_err()
        .contains("dependency_cycle"));
}
#[test]
fn graph_id_and_reference_contract() {
    for tasks in [
        json!({"bad ID":{"depends_on":[]}}),
        json!({"a":{"depends_on":["a"]}}),
        json!({"a":{"depends_on":["missing"]}}),
        json!({"a":{"depends_on":[]},"b":{"depends_on":["a","a"]}}),
        json!({"a":{"depends_on":[false]}}),
    ] {
        assert!(execute(json!({"op":"dependency_validate","tasks":tasks})).is_err());
    }
    invoke(
        "dependency_validate",
        json!({"tasks":{"a":{"depends_on":[]},"ac-DB-001":{"depends_on":["a"]}}}),
    );
}
fn ticket(queue: &Value, nonce: &str) -> (Value, String) {
    let body = invoke(
        "fence_new_body",
        json!({"queue":queue,"task":"task","slot":"worker","inbox":[{"name":"한글","ratio":0.0000001}],"definition":"a".repeat(64),"nonce":nonce}),
    );
    let canonical = body.to_string();
    let ticket = invoke("fence_seal", json!({"body":body,"canonical":canonical}));
    (ticket, canonical)
}
#[test]
fn fencing_stale_generation_and_projection() {
    let mut q =
        json!({"relay_fenced":true,"job_id":"job","position":"staff","stages":[{"id":"plan"}]});
    let (first, first_bytes) = ticket(&q, "0123456789abcdef0123456789abcdef");
    q["relay_generation"] = first["generation"].clone();
    q["relay_assignment"] = first.clone();
    invoke(
        "fence_validate",
        json!({"queue":q,"ticket":first,"canonical":first_bytes}),
    );
    assert_eq!(
        invoke(
            "fence_is_current",
            json!({"queue":q,"ticket":first,"canonical":first_bytes})
        ),
        true
    );
    let (second, bytes) = ticket(&q, "11111111111111112222222222222222");
    q["relay_generation"] = second["generation"].clone();
    q["relay_assignment"] = second.clone();
    assert_eq!(second["generation"], 2);
    assert_eq!(
        invoke(
            "fence_is_current",
            json!({"queue":q,"ticket":first,"canonical":bytes})
        ),
        false
    );
    assert!(execute(
        json!({"op":"fence_validate","queue":q,"ticket":first,"canonical":first_bytes})
    )
    .is_err());
    let mut projection = second.clone();
    let p = projection.as_object_mut().unwrap();
    p.remove("definition_sha256");
    let inbox = p.remove("inbox").unwrap();
    p.insert("inbox_messages".into(), inbox);
    p.insert("stage".into(), json!("plan"));
    assert_eq!(
        invoke(
            "fence_is_current",
            json!({"queue":q,"ticket":projection,"canonical":bytes})
        ),
        true
    );
    projection["extra"] = json!(true);
    assert_eq!(
        invoke(
            "fence_is_current",
            json!({"queue":q,"ticket":projection,"canonical":bytes})
        ),
        false
    );
    assert!(execute(json!({"op":"fence_require_actor","queue":q,"actor":first["actor"]})).is_err());
    assert_eq!(
        invoke("fence_matches_claim", json!({"row":{},"ticket":{}})),
        false
    );
}
fn record(payload: Value) -> Value {
    let canonical = payload.to_string();
    let digest = sha(canonical.as_bytes());
    json!({"canonical":canonical,"digest":digest})
}
#[test]
fn journal_fold_legacy_snapshots_and_deltas_without_hash_reencoding() {
    let raw = format!(
        r#"{{"seq":1,"prev_digest":"{START}","kind":"run_created","data":{{"ratio":1e-07,"exact":9007199254740993123456789}},"snapshot":{{"tasks":{{"a":{{"status":"sleeping","counter":9007199254740993123456789}}}},"component_overrides":{{}}}}}}"#
    );
    let a = json!({"canonical":raw,"digest":sha(raw.as_bytes())});
    let b = record(
        json!({"seq":2,"prev_digest":a["digest"],"delta":{"tasks":{"b":{"status":"ready"}}}}),
    );
    let c = record(
        json!({"seq":3,"prev_digest":b["digest"],"snapshot":{"tasks":{"a":{"status":"verified"}},"component_overrides":{}}}),
    );
    let d = record(
        json!({"seq":4,"prev_digest":c["digest"],"delta":{"tasks":{"c":{"status":"running"}},"component_overrides":{"c":{"x":true}}}}),
    );
    let first = invoke(
        "journal_fold",
        json!({"seq":0,"previous":START,"has_state":false,"records":[a,b]}),
    );
    assert_eq!(first["seq"], 2);
    assert_eq!(
        first["patch"]["tasks"]["a"]["counter"].to_string(),
        "9007199254740993123456789"
    );
    let result = invoke(
        "journal_fold",
        json!({"seq":2,"previous":first["last_digest"],"has_state":true,"records":[c,d]}),
    );
    assert_eq!(
        result["patch"],
        json!({"tasks":{"a":{"status":"verified"},"c":{"status":"running"}},"component_overrides":{"c":{"x":true}}})
    );
    let tampered =
        json!({"canonical":raw.replace("run_created","forged"),"digest":sha(raw.as_bytes())});
    assert!(execute(
        json!({"op":"journal_fold","seq":0,"previous":START,"has_state":false,"records":[tampered]})
    )
    .unwrap_err()
    .contains("corrupt_event_chain"));
}
#[test]
fn journal_rejects_missing_snapshot_and_sequence_gap() {
    let a = record(json!({"seq":1,"prev_digest":START,"delta":{"tasks":{}}}));
    assert!(execute(
        json!({"op":"journal_fold","seq":0,"previous":START,"has_state":false,"records":[a]})
    )
    .is_err());
    let b = record(
        json!({"seq":2,"prev_digest":START,"snapshot":{"tasks":{},"component_overrides":{}}}),
    );
    assert!(execute(
        json!({"op":"journal_fold","seq":0,"previous":START,"has_state":false,"records":[b]})
    )
    .is_err());
}
fn transition(
    action: &str,
    status: &str,
    enabled: bool,
    attempts: u64,
    ready: bool,
    managed: bool,
) -> Result<Value, String> {
    execute(
        json!({"op":"task_transition","action":action,"status":status,"enabled":enabled,"attempts":attempts,
        "max_attempts":2,"ready":ready,"blocked":if ready{vec![]}else{vec!["dependency"]},"managed_active_relay":managed}),
    )
}
#[test]
fn lifecycle_success_and_rejection_preserve_contract() {
    assert_eq!(
        transition("enable", "sleeping", false, 0, true, false).unwrap(),
        json!({"status":"ready","enabled":true,"attempts":0})
    );
    assert_eq!(
        transition("start", "ready", true, 1, true, false).unwrap()["attempts"],
        2
    );
    assert_eq!(
        transition("retry", "blocked", true, 1, true, false).unwrap()["attempts"],
        1
    );
    assert_eq!(
        transition("resume", "paused", true, 1, true, false).unwrap()["attempts"],
        1
    );
    assert_eq!(
        transition("start", "ready", true, 2, true, false).unwrap_err(),
        "attempt_budget_exhausted"
    );
    assert_eq!(
        transition("start", "ready", true, 0, false, false).unwrap_err(),
        "task_not_ready:dependency"
    );
    assert_eq!(
        transition("disable", "running", true, 1, true, true).unwrap_err(),
        "managed_active_relay_requires_verified_stop"
    );
    assert_eq!(
        transition("disable", "verified", true, 1, true, false).unwrap_err(),
        "cannot_disable_submitted_or_verified_task"
    );
    assert!(transition("pause", "sleeping", true, 0, true, false).is_err());
    assert!(transition("submit", "running", true, 1, true, false).is_err());
}

#[test]
fn borrowed_raw_journal_matches_string_batch() {
    let raw = format!(
        r#"{{"seq":1,"prev_digest":"{START}","snapshot":{{"tasks":{{"a":{{"cost":1e-07,"n":9007199254740993123456789}}}},"component_overrides":{{}}}}}}"#
    );
    let digest = sha(raw.as_bytes());
    let batch = format!(
        r#"{{"seq":0,"previous":"{START}","has_state":false,"records":[{{"canonical":{raw},"digest":"{digest}"}}]}}"#
    );
    let actual = boiled_evidence_core::journal::fold_raw(batch.as_bytes()).unwrap();
    let expected = invoke(
        "journal_fold",
        json!({"seq":0,"previous":START,"has_state":false,"records":[{"canonical":raw,"digest":digest}]}),
    );
    assert_eq!(actual, expected);
    let altered = batch.replace("9007199254740993123456789", "9007199254740993123456788");
    assert!(boiled_evidence_core::journal::fold_raw(altered.as_bytes())
        .unwrap_err()
        .contains("corrupt_event_chain"));
}
