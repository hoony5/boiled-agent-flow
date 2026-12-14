use boiled_evidence_core::execute;
use serde_json::{json, Value};
fn run(op: &str, mut v: Value) -> Value {
    v["op"] = json!(op);
    execute(v).unwrap()
}
fn metric(kind: &str, op: &str, target: Value, minimum: u64) -> Value {
    json!({"id":"measure","kind":kind,"operator":op,"target":target,"minimum_samples":minimum})
}
#[test]
fn observed_metrics_do_not_replace_unknown_or_stale_samples() {
    let m = metric("gauge", "<=", json!(300), 100);
    assert!(run("metric_project", json!({"metric":m,"observations":[]}))["current"].is_null());
    let r = run(
        "metric_project",
        json!({"metric":m,"observations":[{"value":250,"sample_count":100},{"value":240,"sample_count":99}]}),
    );
    assert_eq!(r["current"], 240);
    assert_eq!(r["samples"], 99);
    assert_eq!(r["passed"], false);
    let r = run(
        "metric_project",
        json!({"metric":metric("ratio",">=",json!(99),100),"observations":[{"numerator":99,"denominator":100}]}),
    );
    assert_eq!(r["passed"], true);
    assert_eq!(r["current"], 99.0);
}
#[test]
fn counter_progress_and_missing_observations() {
    let m = metric("counter", ">=", json!(3), 0);
    let r = run(
        "metrics_project",
        json!({"metrics":[m],"observations":{"measure":[{"delta":2}]}}),
    );
    assert_eq!(r[0]["current"], 2);
    assert_eq!(r[0]["progress_percent"], 66.67);
    assert_eq!(r[0]["passed"], false);
    let r = run("metrics_project", json!({"metrics":[m],"observations":{}}));
    assert_eq!(r[0]["passed"], false);
    assert!(r[0]["current"].is_null());
}
#[test]
fn completion_is_not_rounded_into_acceptance() {
    let ac: Vec<_> = (0..30000).map(|n| format!("ac-{n}")).collect();
    let r = run(
        "mission_progress",
        json!({"tasks":[{"stage":"qa","acceptance":ac,"passed_ac":ac,"verified":true},
        {"stage":"qa","acceptance":["last"],"passed_ac":[],"verified":false}]}),
    );
    assert_eq!(r["completion_pct"], 100.0);
    assert_eq!(r["status"], "INCOMPLETE");
    assert_eq!(r["acceptance"]["remaining"], 1);
}
#[test]
fn readiness_and_waypoints_remain_evidence_only() {
    let r = run(
        "task_readiness",
        json!({"enabled":true,"dependencies":[{"id":"a","verified":false},{"id":"b","verified":true}],
        "components":[{"id":"missing","enabled":true,"available":false},{"id":"off","enabled":false,"available":false}]}),
    );
    assert_eq!(r, json!({"ready":false,"blocked":["a","missing"]}));
    let r = run(
        "milestone_rollup",
        json!({"leaves":[{"verified":true,"proofs":[]},{"verified":false,"proofs":[0,20,100]}]}),
    );
    assert_eq!(r[1]["status"], "complete");
    assert_eq!(r[2]["status"], "partial");
    assert_eq!(r[5]["completed_leaves"], 1);
}
#[test]
fn rank_uses_host_vocabulary_and_rejects_unrelated_candidates() {
    let hits = json!([
        {"chunk_id":"b","skill_name":"domain-native","heading_path":["API"],"description":"Rust boundary","content":"Rust API domain validation","facets":{"verification":true}},
        {"chunk_id":"a","skill_name":"other-unity","heading_path":["API"],"description":"Rust domain","content":"Rust API domain validation","facets":{}},
        {"chunk_id":"c","skill_name":"unrelated","heading_path":[],"description":"","content":"API","facets":{}}
    ]);
    let r = run(
        "skill_rank",
        json!({"hits":hits,"tokens":["rust","api","domain"],
        "owners":["domain-native"],"weak_terms":["api"],"technologies":["rust","unity"],
        "penalty_technologies":["rust","unity"],"families":[],"dimensions":["verification"],
        "phase_dimension":"verification","cross_domain":true,"has_job":true}),
    );
    assert_eq!(r.as_array().unwrap().len(), 1);
    assert_eq!(r[0]["index"], 0);
    assert_eq!(r[0]["matched_terms"], json!(["api", "domain", "rust"]));
    assert_eq!(r[0]["retrieval_score"], 32);
}

#[test]
fn ranking_preserves_duplicate_weights_and_cross_field_aliases() {
    let r = run(
        "skill_rank",
        json!({"hits":[{"chunk_id":"a","skill_name":"storage","heading_path":["rollback"],
        "description":"snapshot","content":"verify","facets":{}}],
        "tokens":["verify","verify","verify snapshot","storage rollback"],"owners":["storage"],
        "weak_terms":[],"technologies":[],"penalty_technologies":[],"families":[],
        "dimensions":[],"phase_dimension":null,"cross_domain":true,"has_job":false}),
    );
    assert_eq!(
        r,
        json!([{"index":0,"retrieval_score":8,
        "matched_terms":["storage rollback","verify","verify snapshot"]}])
    );
}

#[test]
fn invalid_claims_and_unearned_completion_are_not_projected() {
    let r = run(
        "metric_project",
        json!({"metric":{"kind":"counter","operator":"<=","target":10,"minimum_samples":1,"execution_authorized":true},"observations":[{"delta":20}]}),
    );
    assert_eq!(r["passed"], false);
    assert_eq!(r["progress_percent"], 0.0);
    assert!(r.get("execution_authorized").is_none());
    let r = run(
        "metric_project",
        json!({"metric":metric("ratio",">=",json!(90),20),"observations":[{"numerator":1,"denominator":1}]}),
    );
    assert_eq!(r["progress_percent"], 0.0);
    assert!(execute(json!({"op":"mission_progress","tasks":[{"stage":"qa","acceptance":["a","a"],"verified":true,"passed_ac":["a"]}]})).is_err());
    assert_eq!(
        run(
            "task_readiness",
            json!({"enabled":false,"dependencies":[],"components":[]})
        )["reason"],
        "task_disabled"
    );
}
