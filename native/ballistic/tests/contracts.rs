use boiled_ballistic_core::{
    capacity,
    common::{digest, Bounds, Task, Tasks},
    execute, respond, trajectory,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn fixture() -> Value {
    json!({
        "a":{"duration":{"lower":2,"upper":3}},
        "b":{"duration":{"lower":3,"upper":5}},
        "c":{"duration":{"lower":1,"upper":2},"depends_on":["a","b"]}
    })
}
fn run(op: &str, extra: Value) -> Value {
    let mut request = extra;
    request["op"] = json!(op);
    execute(request).unwrap()
}
#[test]
fn legacy_window_rejects_inverted_negative_and_unobservable_invalid_bounds() {
    for (duration, parents) in [
        (
            json!({"lower":-2,"upper":1}),
            json!([{"earliest_finish":10,"latest_finish":10}]),
        ),
        (json!({"lower":10,"upper":5}), json!([])),
        (
            json!({"lower":0,"upper":0}),
            json!([{"earliest_finish":10,"latest_finish":5}]),
        ),
        (
            json!({"lower":0,"upper":-1}),
            json!([{"earliest_finish":0,"latest_finish":null}]),
        ),
        (
            json!({"lower":0,"upper":null}),
            json!([{"earliest_finish":0,"latest_finish":null},{"earliest_finish":0,"latest_finish":-1}]),
        ),
        (
            json!({"lower":(1u64<<53)+1,"upper":(1u64<<53) as f64}),
            json!([]),
        ),
    ] {
        assert_eq!(
            execute(json!({"op":"window","duration":duration,"parents":parents})).unwrap_err(),
            "invalid_duration_bounds"
        );
    }
    // Mixed integer/float rounding must not turn valid inputs into an
    // inverted output interval.
    assert_eq!(
        execute(json!({"op":"window","duration":{"lower":1,"upper":1.0},
        "parents":[{"earliest_finish":1u64<<53,"latest_finish":1u64<<53}]}))
        .unwrap_err(),
        "duration_overflow"
    );
    assert_eq!(
        respond(br#"{"op":"order","dependencies":{"a":[],"a":[]}}"#)["ok"],
        false
    );
    assert_eq!(
        run(
            "window",
            json!({"duration":{"lower":0.5,"upper":1.25},"parents":[{"earliest_finish":1.25,"latest_finish":2.0}]})
        ),
        json!({"earliest_start":1.25,"latest_start":2.0,"earliest_finish":1.75,"latest_finish":3.25})
    );
}
#[test]
fn capacity_and_fixed_edges() {
    let r = run(
        "compare",
        json!({"tasks":fixture(),"max_workers":2,"node_budget":20000}),
    );
    assert_eq!(
        r["serial"]["selected"]["window_ms"],
        json!({"lower":6,"upper":10})
    );
    assert_eq!(
        r["scaled"]["selected"]["window_ms"],
        json!({"lower":4,"upper":7})
    );
    assert_eq!(r["scaled"]["optimality_proven"], true);
    let r = run(
        "schedule",
        json!({"tasks":fixture(),"max_workers":4,
        "serialization_edges":[["b","a"]]}),
    );
    assert_eq!(r["selected"]["window_ms"], json!({"lower":6,"upper":10}));
}
#[test]
fn exact_search_and_budget() {
    let tasks: BTreeMap<_, _> = [8, 7, 6, 5, 4]
        .into_iter()
        .enumerate()
        .map(|(i, d)| (i.to_string(), json!({"duration":{"lower":d,"upper":d}})))
        .collect();
    let r = run(
        "schedule",
        json!({"tasks":tasks,"max_workers":2,"node_budget":20000}),
    );
    assert_eq!(r["selected"]["window_ms"]["upper"], 15);
    assert_eq!(r["optimality_proven"], true);
    let r = run(
        "schedule",
        json!({"tasks":tasks,"max_workers":2,"node_budget":1}),
    );
    assert_eq!(r["optimality_proven"], false);
    assert_eq!(r["optimization"]["objective_lower_ms"], 15);
    assert_eq!(r["optimization"]["objective_upper_ms"], 17);
}
fn ev(seq: u64, at: u64, status: &str, attempts: u64) -> Value {
    json!({"seq":seq,"at_ms":at,"updates":{"a":{"status":status,"attempts":attempts,"enabled":true}}})
}
#[test]
fn replay_overrun_and_no_fake_acceptance() {
    let r = run(
        "replay",
        json!({"tasks":fixture(),"events":[ev(1,0,"running",1)],"as_of_ms":3}),
    );
    assert_eq!(
        r["tasks"]["a"]["remaining_duration_ms"]["upper"],
        Value::Null
    );
    assert_eq!(r["conditional_remaining_ms"]["upper"], Value::Null);
    let r = run(
        "replay",
        json!({"tasks":fixture(),"events":[ev(1,0,"running",1),ev(2,2,"submitted",1)]}),
    );
    assert_eq!(r["host_verified_tasks"], 0);
    assert_eq!(r["conditional_remaining_ms"]["upper"], Value::Null);
}
#[test]
fn replay_digest_and_clock_regression() {
    let request =
        json!({"op":"replay","tasks":fixture(),"events":[ev(1,2,"running",1),ev(2,1,"running",1)]});
    let a = execute(request.clone()).unwrap();
    assert_eq!(a, execute(request).unwrap());
    assert_eq!(a["clock_reliable"], false);
    assert!(a["tasks"]["a"]["remaining_duration_ms"]["upper"].is_null());
}
#[test]
fn accepted_sample_has_exact_duration() {
    let r = run(
        "replay",
        json!({"tasks":fixture(),"events":[ev(1,0,"running",1),ev(2,4,"verified",1)]}),
    );
    assert_eq!(r["calibration"]["samples"]["a"]["outside_ms"], 1);
    assert_eq!(r["calibration"]["covered"], 0);
    assert_eq!(r["host_verified_tasks"], 1);
}
#[test]
fn remaining_capacity_keeps_running_slots() {
    let tasks: Tasks = serde_json::from_value(fixture()).unwrap();
    let mut replay = trajectory::Replay::initial(&tasks);
    let event = serde_json::from_value(json!({"seq":2,"at_ms":0,"updates":{
        "a":{"status":"running","attempts":1,"enabled":true},
        "b":{"status":"running","attempts":1,"enabled":true}}}))
    .unwrap();
    replay.consume(&event).unwrap();
    let r = run(
        "remaining",
        json!({"tasks":tasks,"replay":replay,"max_workers":1}),
    );
    assert_eq!(r["status"], "BLOCKED");
    assert_eq!(r["observed_running_exceeds_capacity"], true);
    let r = run(
        "remaining",
        json!({"tasks":tasks,"replay":replay,"max_workers":2,"as_of_ms":1}),
    );
    assert_eq!(r["occupied_tasks"], json!(["a", "b"]));
    assert_eq!(r["selected"]["window_ms"], json!({"lower":3,"upper":6}));
}
#[test]
fn from_projection_rejects_mutation() {
    let tasks: Tasks = serde_json::from_value(fixture()).unwrap();
    let replay = trajectory::Replay::initial(&tasks);
    let mut p = trajectory::project(&tasks, &replay, &vec![], None).unwrap();
    p["tasks"]["a"]["status"] = json!("verified");
    assert!(capacity::from_projection(&tasks, &vec![], &p, 2)
        .unwrap_err()
        .contains("digest"));
}
fn sample(n: u64, elapsed: u64) -> Value {
    json!({"run_id":n.to_string(),"task_id":"job","cohort":"same",
        "source_sha256":format!("{n:064x}"),"declared":{"lower":10,"upper":20},
        "observed_ms":elapsed})
}
#[test]
fn calibration_holdout_and_rank() {
    let train: Vec<_> = (1..=9).map(|i| sample(i, 20 + i)).collect();
    let r = run(
        "fit",
        json!({"training":train,"holdout":[sample(10,40)],"cohort":"same",
        "target_per_mille":900}),
    );
    assert_eq!(r["rank"], 9);
    assert_eq!(r["correction"]["upper_expansion_ms"], 9);
    assert_eq!(r["holdout_adjusted"]["total_outside_ms"], 11);
    assert_eq!(r["exchangeability_verified"], false);
}
#[test]
fn leakage_and_invalid_inputs() {
    let reply = respond(
        &serde_json::to_vec(&json!({"op":"fit","training":[sample(1,25)],
        "holdout":[sample(1,30)],"cohort":"same"}))
        .unwrap(),
    );
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"], "calibration_run_leakage");
    assert!(execute(json!({"op":"schedule","tasks":fixture(),"max_workers":true})).is_err());
    assert!(
        execute(json!({"op":"schedule","tasks":fixture(),"max_workers":1,
        "serialization_edges":[["c","a"]]}))
        .is_err()
    );
    assert!(
        execute(json!({"op":"replay","tasks":fixture(),"events":[ev(2,0,"ready",0)]})).is_err()
    );
}
#[test]
fn checked_overflow_and_unknown() {
    let tasks = Tasks::from([
        (
            "a".into(),
            Task {
                duration: Bounds {
                    lower: u64::MAX,
                    upper: Some(u64::MAX),
                },
                depends_on: vec![],
                held: false,
            },
        ),
        (
            "b".into(),
            Task {
                duration: Bounds {
                    lower: 1,
                    upper: Some(1),
                },
                depends_on: vec!["a".into()],
                held: false,
            },
        ),
    ]);
    assert!(capacity::schedule(&tasks, 1, &vec![], None).is_err());
    let r = run(
        "schedule",
        json!({"tasks":{"a":{"duration":{"lower":0,"upper":null}}},
        "max_workers":2,"node_budget":20000}),
    );
    assert_eq!(r["optimization"]["termination"], "UNKNOWN_DURATION");
    assert_eq!(r["optimality_proven"], false);
    exact_legacy_window_boundary();
}

fn exact_legacy_window_boundary() {
    for (a, b, expected) in [
        (
            json!(1u64 << 53),
            json!((1u64 << 53) + 1),
            json!((1u64 << 53) + 1),
        ),
        (
            json!((1u64 << 53) + 1),
            json!((1u64 << 53) as f64),
            json!((1u64 << 53) + 1),
        ),
        (
            json!(u64::MAX),
            json!(u64::MAX as f64),
            json!(u64::MAX as f64),
        ),
        (json!(0), json!(0.5), json!(0.5)),
    ] {
        for (first, second) in [(&a, &b), (&b, &a)] {
            let r = run(
                "window",
                json!({"duration":{"lower":0,"upper":null},
                "parents":[{"earliest_finish":first,"latest_finish":first},
                           {"earliest_finish":second,"latest_finish":second}]}),
            );
            assert_eq!(r["earliest_start"], expected);
            assert!(r["latest_finish"].is_null());
        }
    }
}
#[test]
fn digest_is_ascii_canonical() {
    let a = json!({"z":"한글🚀\u{7f}","a":[1,true,null]});
    let expected = format!(
        "{:x}",
        sha2::Sha256::digest(br#"{"a":[1,true,null],"z":"\ud55c\uae00\ud83d\ude80\u007f"}"#)
    );
    assert_eq!(digest(&a), expected);
}
use sha2::Digest;
