//! Core behavioral properties; host authorization and real I/O stay separate.
use boiled_evidence_core::{
    execute, fencing, graph,
    lifecycle::{transition, Action, Input, Status},
    provider_policy,
};
use proptest::prelude::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use Status::*;

const STATES: [Status; 7] = [
    Sleeping, Ready, Running, Paused, Blocked, Submitted, Verified,
];
const ACTIONS: [Action; 7] = [
    Action::Enable,
    Action::Disable,
    Action::Start,
    Action::Pause,
    Action::Resume,
    Action::Block,
    Action::Retry,
];

#[derive(Clone, Copy, Debug)]
struct State(Status, bool, u64);

// Independent transition relation, indexed by action, with separate guards.
const FROM: [&[Status]; 7] = [
    &[Sleeping, Ready, Paused, Blocked],
    &[Sleeping, Ready, Running, Paused, Blocked],
    &[Sleeping, Ready],
    &[Running],
    &[Paused],
    &[Running, Paused, Ready],
    &[Blocked],
];

fn expected(s: State, a: usize, budget: u64, ready: bool, managed: bool) -> Option<State> {
    let State(status, enabled, attempts) = s;
    if !FROM[a].contains(&status)
        || (a == 1 && managed)
        || ([2, 4, 6].contains(&a) && !ready)
        || ([4, 6].contains(&a) && !enabled)
        || ([2, 6].contains(&a) && attempts >= budget)
    {
        return None;
    }
    Some(match a {
        0 => State(
            if [Sleeping, Ready].contains(&status) {
                if ready {
                    Ready
                } else {
                    Sleeping
                }
            } else {
                status
            },
            true,
            attempts,
        ),
        1 => State(
            if [Running, Paused].contains(&status) {
                Paused
            } else {
                Sleeping
            },
            false,
            attempts,
        ),
        2 => State(Running, enabled, attempts + 1),
        3 => State(Paused, enabled, attempts),
        4 => State(Running, enabled, attempts),
        5 => State(Blocked, enabled, attempts),
        6 => State(Ready, enabled, attempts),
        _ => unreachable!(),
    })
}

fn value(s: State) -> Value {
    json!({"status":s.0,"enabled":s.1,"attempts":s.2})
}

fn apply(s: State, a: usize, budget: u64, ready: bool, managed: bool) -> Result<Value, String> {
    transition(Input {
        action: ACTIONS[a],
        status: s.0,
        enabled: s.1,
        attempts: s.2,
        max_attempts: budget,
        ready,
        blocked: vec!["dependency".into()],
        managed_active_relay: managed,
    })
    .map(|v| json!(v))
}

#[test]
fn lifecycle_finite_guard_matrix() {
    let values = [0, 1, 2, u64::MAX - 1, u64::MAX];
    for status in STATES {
        for enabled in [false, true] {
            for attempts in values {
                for budget in values {
                    for ready in [false, true] {
                        for managed in [false, true] {
                            for a in 0..ACTIONS.len() {
                                let s = State(status, enabled, attempts);
                                assert_eq!(apply(s,a,budget,ready,managed).ok(),
                                    expected(s,a,budget,ready,managed).map(value),
                                    "{s:?} action={a} budget={budget} ready={ready} managed={managed}");
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(execute(
        json!({"op":"task_transition","action":"submit","status":"running",
        "enabled":true,"attempts":1,"max_attempts":2,"ready":true,
        "blocked":[],"managed_active_relay":false})
    )
    .is_err());
    for (s, a, budget, ready, managed, reason) in [
        (
            State(Ready, true, 2),
            2,
            2,
            true,
            false,
            "attempt_budget_exhausted",
        ),
        (
            State(Ready, true, 0),
            2,
            2,
            false,
            false,
            "task_not_ready:dependency",
        ),
        (
            State(Running, true, 1),
            1,
            2,
            true,
            true,
            "managed_active_relay_requires_verified_stop",
        ),
        (
            State(Verified, true, 1),
            1,
            2,
            true,
            false,
            "cannot_disable_submitted_or_verified_task",
        ),
    ] {
        assert_eq!(apply(s, a, budget, ready, managed).unwrap_err(), reason);
    }
}

fn graph_matrix() -> impl Strategy<Value = Vec<Vec<bool>>> {
    (1usize..=7)
        .prop_flat_map(|n| prop::collection::vec(prop::collection::vec(any::<bool>(), n), n))
}

// Warshall closure detects cycles independently of the production iterative DFS.
fn cyclic(matrix: &[Vec<bool>]) -> bool {
    let mut reachable = matrix.to_vec();
    for k in 0..reachable.len() {
        for i in 0..reachable.len() {
            for j in 0..reachable.len() {
                let path = reachable[i][k] && reachable[k][j];
                reachable[i][j] |= path;
            }
        }
    }
    (0..reachable.len()).any(|i| reachable[i][i])
}

fn graph_json(matrix: &[Vec<bool>]) -> Value {
    Value::Object(
        matrix
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let ds: Vec<_> = row
                    .iter()
                    .enumerate()
                    .filter(|(_, x)| **x)
                    .map(|(j, _)| format!("t{j}"))
                    .collect();
                (format!("t{i}"), json!({"depends_on":ds}))
            })
            .collect(),
    )
}

fn new_ticket(q: &Value, nonce: u128, inbox: &Value) -> (Value, String) {
    let body = fencing::new_body(
        q,
        &json!("task"),
        "slot",
        inbox,
        &json!("a".repeat(64)),
        &format!("{nonce:032x}"),
    )
    .unwrap();
    let raw = body.to_string();
    let ticket = fencing::seal(&body, &raw).unwrap();
    (ticket, raw)
}

fn provider_config(provider: &str, live: bool, ack: bool) -> Value {
    json!({"provider":provider,"live":live,"cost_acknowledged":ack,"max_calls":null,
        "max_seconds":null,"max_parallel":null,"max_log_bytes":null,"max_output_tokens":null})
}

fn providers() -> Vec<String> {
    ["fixture", "paid"].map(String::from).to_vec()
}

fn limits() -> impl Strategy<Value = (Value, bool)> {
    prop_oneof![
        Just((Value::Null, true)),
        (1..=u64::MAX).prop_map(|n| (json!(n), true)),
        (-100i64..=0).prop_map(|n| (json!(n), false)),
        any::<bool>().prop_map(|v| (json!(v), false)),
        Just((json!(1.5), false)),
        ".{0,8}".prop_map(|v| (json!(v), false)),
    ]
}

#[test]
fn provider_approval_truth_table() {
    for provider in ["fixture", "paid", "unknown"] {
        for live in [false, true] {
            for ack in [false, true] {
                let expected = match (provider, live, ack) {
                    ("fixture", false, false) | ("paid", true, true) => Ok(()),
                    ("fixture", _, _) => Err("queue_provider_fixture_disallows_live".to_owned()),
                    ("paid", _, _) => Err("queue_provider_live_cost_ack_required".to_owned()),
                    _ => Err("queue_provider_not_supported".to_owned()),
                };
                assert_eq!(
                    provider_policy::settings(
                        &provider_config(provider, live, ack),
                        &providers(),
                        "fixture"
                    ),
                    expected
                );
            }
        }
    }
}

proptest! {
    #[test]
    fn lifecycle_histories_respect_attempt_budget(actions in prop::collection::vec((0usize..7,any::<bool>(),any::<bool>()),1..80), budget in 0u64..=5) {
        let mut s=State(Sleeping,false,0);
        for (a,ready,managed) in actions {
            let next=expected(s,a,budget,ready,managed);
            prop_assert_eq!(apply(s,a,budget,ready,managed).ok(),next.map(value));
            if let Some(next)=next { s=next; }
            prop_assert!(s.2<=budget);
        }
    }

    #[test]
    fn dependency_graph_iff_acyclic(matrix in graph_matrix()) {
        prop_assert_eq!(graph::validate(&graph_json(&matrix)).is_ok(),!cyclic(&matrix));
    }

    #[test]
    fn ticket_identity_is_exact_and_stale_generation_cannot_authorize(generation in 0u64..(u64::MAX-1),nonce in any::<u128>(), inbox_text in ".{0,24}") {
        let mut q=json!({"relay_fenced":true,"relay_generation":generation,"job_id":"job",
            "position":"staff","status":"ready","stages":[{"id":"plan"}]});
        let inbox=json!([{"name":inbox_text,"unicode":"한글","ratio":0.0000001}]);
        let (first,raw)=new_ticket(&q,nonce,&inbox);
        prop_assert_eq!(&first["ticket"],&json!(format!("{:x}",Sha256::digest(raw.as_bytes()))));
        prop_assert_eq!(&first["generation"],&json!(generation+1));
        q["relay_generation"]=first["generation"].clone();
        q["relay_assignment"]=first.clone();
        prop_assert!(fencing::validate(&q,&first,&raw).is_ok());
        prop_assert!(fencing::is_current(&q,&first,&raw));
        for field in first.as_object().unwrap().keys() {
            let mut bad=first.clone(); bad[field]=Value::Null;
            prop_assert!(!fencing::is_current(&q,&bad,&raw),"field={}",field);
        }
        let (second,raw2)=new_ticket(&q,nonce ^ (1u128<<127),&inbox);
        q["relay_generation"]=second["generation"].clone();
        q["relay_assignment"]=second.clone();
        prop_assert_eq!(&second["generation"],&json!(generation+2));
        prop_assert!(fencing::validate(&q,&second,&raw2).is_ok());
        prop_assert!(!fencing::is_current(&q,&first,&raw2));
        prop_assert!(fencing::validate(&q,&first,&raw).is_err());
        prop_assert!(fencing::require_actor(&q,&first["actor"]).is_err());
        prop_assert!(fencing::require_actor(&q,&second["actor"]).is_ok());
        let mut projection=second.clone();
        let p=projection.as_object_mut().unwrap();
        p.remove("definition_sha256"); let v=p.remove("inbox").unwrap();
        p.insert("inbox_messages".into(),v); p.insert("stage".into(),json!("plan"));
        prop_assert!(fencing::is_current(&q,&projection,&raw2));
        projection["extra"]=json!(true);
        prop_assert!(!fencing::is_current(&q,&projection,&raw2));
    }

    #[test]
    fn optional_provider_limits_only_accept_positive_integers((limit,valid) in limits()) {
        for field in ["max_seconds","max_calls","max_parallel","max_output_tokens","max_log_bytes"] {
            let mut cfg=provider_config("paid",true,true);
            cfg[field]=limit.clone();
            let expected = if valid { Ok(()) } else if field=="max_parallel" {
                Err("queue_provider_parallel_limit_invalid".to_owned())
            } else {
                Err("queue_provider_resource_limit_invalid".to_owned())
            };
            prop_assert_eq!(provider_policy::settings(&cfg,&providers(),"fixture"),expected,"field={}",field);
        }
    }
}

#[test]
fn fence_generation_overflow_and_empty_claims_fail_closed() {
    let (first, _) = new_ticket(&json!({"job_id":"job","position":"staff"}), 0, &json!([]));
    assert_eq!(first["generation"], 1);
    let q = json!({"relay_generation":u64::MAX,"job_id":"job","position":"staff"});
    assert!(fencing::new_body(
        &q,
        &json!("task"),
        "slot",
        &json!([]),
        &json!("a".repeat(64)),
        "0123456789abcdef0123456789abcdef"
    )
    .is_err());
    assert!(!fencing::matches_claim(&json!({}), &json!({})));
}
