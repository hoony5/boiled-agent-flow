use boiled_evidence_core::{adaptive, common::sha, dispatch, worker_observation};
use serde_json::{json, Value};
#[test]
fn priority_diamond_counts_distinct_descendants() {
    let g = json!({"a":{"depends_on":[]},"b":{"depends_on":["a"]},"c":{"depends_on":["a"]},"d":{"depends_on":["b","c"]},"e":{"depends_on":[]}});
    assert_eq!(
        dispatch::priority(&g).unwrap(),
        json!(["a", "b", "c", "d", "e"])
    );
    let mut g = g;
    g["a"]["depends_on"] = json!(["d"]);
    assert!(dispatch::priority(&g).is_err());
}
#[test]
fn priority_does_not_recurse_on_long_chain() {
    let mut tasks = serde_json::Map::new();
    for i in 0..6000 {
        tasks.insert(
            format!("t{i:04}"),
            json!({"depends_on":if i==0{vec![]}else{vec![format!("t{:04}",i-1)]}}),
        );
    }
    let v = dispatch::priority(&Value::Object(tasks)).unwrap();
    assert_eq!(v[0], "t0000");
    assert_eq!(v[5999], "t5999");
}
#[test]
fn occupancy_reserves_unknown_running_owners() {
    let rows = json!([{"task":"a","status":"running","queue_status":"claimed","owner":"slot-b"},
        {"task":"b","status":"running","queue_status":"claimed","owner":null},
        {"task":"c","status":"running","queue_status":"done","owner":"slot-d"},
        {"task":"d","status":"ready","owner":"slot-d"}]);
    let actors = vec!["slot-a", "slot-b", "slot-c", "slot-d"]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert_eq!(
        dispatch::occupancy(rows.as_array().unwrap(), &actors).unwrap(),
        json!({"active":["a","b"],"available":["slot-c","slot-d"]})
    );
}
fn route(
    mode: &str,
    current: &str,
    attempts: u64,
    failure: &str,
    effort: &str,
    same: bool,
) -> Value {
    json!({"mode":mode,"current":current,"attempts":attempts,"models":["m0","m1","m2"],
        "legacy":"old2","review":"review","max_attempts":3,"blocked":false,
        "failure_mode":failure,"effort":effort,"same_evidence":same})
}
#[test]
fn routing_respects_cause_not_attempt_count() {
    let r = adaptive::route(&route(
        "cause",
        "old2",
        999,
        "localized_test_failure",
        "high",
        false,
    ))
    .unwrap();
    assert_eq!(r["action"], "repeat");
    assert_eq!(r["model"], "m2");
    let r = adaptive::route(&route("cause", "m0", 1, "reasoning_gap", "low", true)).unwrap();
    assert_eq!(r["action"], "increase_effort");
    assert_eq!(r["reasoning_effort"], "medium");
    let r = adaptive::route(&route(
        "cause",
        "m0",
        1,
        "cross_module_conflict",
        "low",
        true,
    ))
    .unwrap();
    assert_eq!(r["action"], "upgrade");
    assert_eq!(r["model"], "m1");
    assert_eq!(r["reasoning_effort"], "high");
    let r = adaptive::route(&route(
        "cause",
        "review",
        1,
        "contract_change",
        "high",
        true,
    ))
    .unwrap();
    assert_eq!(r["action"], "hold");
    assert!(r["model"].is_null());
    assert_eq!(r["needs_new_fenced_attempt"], false);
}
#[test]
fn legacy_ladder_retains_model_until_escalation() {
    let r = adaptive::route(&route("count", "old2", 2, "", "high", false)).unwrap();
    assert_eq!(r["model"], "old2");
    let r = adaptive::route(&route("count", "old2", 3, "", "high", false)).unwrap();
    assert_eq!(r["action"], "escalate_to_director");
    assert!(adaptive::route(&route("count", "review", 1, "", "high", false)).is_err());
}
#[test]
fn worker_log_observation_never_implies_acceptance() {
    let notice="Exceeded skills context budget. Some skills were not included in the model-visible skills list.";
    let raw = format!(
        "{}\n{}\n{}\n",
        json!({"type":"item.completed","item":{"type":"error","message":notice}}),
        json!({"type":"turn.completed","usage":{"input_tokens":40,"cached_input_tokens":12,"output_tokens":3}}),
        json!({"type":"item.completed","item":{"type":"error","message":"blocked by policy SECRET"}})
    );
    let r = worker_observation::diagnose(raw.as_bytes());
    assert_eq!(r["provider_tool_error_count"], 1);
    assert_eq!(r["provider_skill_notice_count"], 1);
    assert_eq!(r["provider_policy_rejected"], true);
    assert_eq!(r["usage"]["input_tokens"], 40);
    assert_eq!(r["worker_log_sha256_at_exit"], sha(raw.as_bytes()));
    assert!(!r.to_string().contains("SECRET"));
    let status = worker_observation::exit_status(
        &json!({"workspace_valid":true,"tool_errors":0,"exit_code":0}),
    )
    .unwrap();
    assert_eq!(status, "completed_pending_review");
}
#[test]
fn invalid_usage_and_unfinished_notices_remain_unknown_or_errors() {
    let notice="Exceeded skills context budget. All skill descriptions were removed and 9 additional skills were not included in the model-visible skills list.";
    let raw = format!(
        "{}\n{}\n",
        json!({"type":"turn.completed","usage":{"input_tokens":1,"cached_input_tokens":2}}),
        json!({"type":"item.completed","item":{"type":"error","message":notice}})
    );
    let r = worker_observation::diagnose(raw.as_bytes());
    assert_eq!(r["provider_tool_error_count"], 1);
    assert_eq!(r["provider_skill_notice_count"], 0);
    assert_eq!(
        r["usage"],
        json!({"observed":false,"basis":"invalid_provider_usage"})
    );
    let r = worker_observation::diagnose(b"unrelated text\n");
    assert_eq!(
        r["usage"],
        json!({"observed":false,"basis":"provider_usage_not_reported"})
    );
}
