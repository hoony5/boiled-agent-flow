//! Retained behavioral properties: independent arithmetic, order, and search oracles.
use boiled_ballistic_core::{
    calibration::{empirical, Sample},
    common::{dependencies, order, window, Bounds, Task, Tasks, Window},
    execute,
};
use proptest::prelude::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn samples(values: &[u64], start: usize) -> Vec<Sample> {
    values
        .iter()
        .enumerate()
        .map(|(i, &observed_ms)| {
            let id = i + start;
            Sample {
                run_id: format!("run-{id}"),
                task_id: "task-a".into(),
                cohort: "cohort".into(),
                source_sha256: format!("{id:064x}"),
                declared: Bounds {
                    lower: 60_000,
                    upper: Some(120_000),
                },
                observed_ms,
            }
        })
        .collect()
}

fn integer() -> impl Strategy<Value = u64> {
    prop_oneof![
        5 => 0..100_000u64,
        2 => ((1u64 << 53) - 4)..=((1u64 << 53) + 4),
        1 => (u64::MAX - 4)..=u64::MAX,
        1 => any::<u64>(),
    ]
}

fn bounds() -> impl Strategy<Value = Bounds> {
    (integer(), prop::option::of(integer())).prop_map(|(a, b)| Bounds {
        lower: b.map_or(a, |b| a.min(b)),
        upper: b.map(|b| a.max(b)),
    })
}

fn parents() -> impl Strategy<Value = Vec<Window>> {
    prop::collection::vec(bounds(), 0..9).prop_map(|xs| {
        xs.into_iter()
            .map(|b| Window {
                earliest_start: 0,
                latest_start: Some(0),
                earliest_finish: b.lower,
                latest_finish: b.upper,
            })
            .collect()
    })
}

// u128 is an independent arithmetic oracle, not the production checked-add routine.
fn expected_window(d: Bounds, ps: &[Window]) -> Option<Value> {
    let lo = ps.iter().map(|p| p.earliest_finish).max().unwrap_or(0);
    let hi = ps
        .iter()
        .map(|p| p.latest_finish)
        .collect::<Option<Vec<_>>>()
        .map(|xs| xs.into_iter().max().unwrap_or(0));
    let finish = u64::try_from(lo as u128 + d.lower as u128).ok()?;
    let end = match hi.zip(d.upper) {
        Some((a, b)) => Some(u64::try_from(a as u128 + b as u128).ok()?),
        None => None,
    };
    Some(
        json!({"earliest_start":lo,"latest_start":hi,"earliest_finish":finish,"latest_finish":end}),
    )
}

fn dag() -> impl Strategy<Value = Tasks> {
    (1usize..=8).prop_flat_map(|n| {
        prop::collection::vec(any::<u8>(), n).prop_map(move |rows| {
            rows.iter()
                .enumerate()
                .map(|(i, mask)| {
                    let deps = (0..i)
                        .filter(|j| mask & (1 << j) != 0)
                        .map(|j| format!("t{j}"))
                        .collect();
                    (
                        format!("t{i}"),
                        Task {
                            duration: Bounds {
                                lower: 1,
                                upper: Some(2),
                            },
                            depends_on: deps,
                            held: false,
                        },
                    )
                })
                .collect()
        })
    })
}

// Independent exhaustive worker assignment for small independent-job instances.
fn optimum(jobs: &[u64], lanes: &mut [u64]) -> u64 {
    let Some((&head, rest)) = jobs.split_first() else {
        return lanes.iter().copied().max().unwrap_or(0);
    };
    let mut best = u64::MAX;
    for i in 0..lanes.len() {
        lanes[i] += head;
        best = best.min(optimum(rest, lanes));
        lanes[i] -= head;
    }
    best
}

proptest! {
    #[test]
    fn empirical_interval_uses_training_only_and_respects_holdout(
        training in prop::collection::vec(0u64..10_000, 1..16),
        holdout in prop::collection::vec(0u64..10_000, 1..7),
        resolution in 0u64..=1000
    ) {
        let train = samples(&training, 1);
        let test = samples(&holdout, 100);
        let report = empirical(train.clone(), test.clone(), "cohort", 900, resolution).unwrap();
        prop_assert_eq!(&report["automatic_plan_revision"], &json!(false));
        prop_assert_eq!(&report["statistical_confidence"], &Value::Null);
        prop_assert!(empirical(train.clone(), train.clone(), "cohort", 900, resolution).is_err());
        let mut foreign = test;
        foreign[0].task_id = "other-task".into();
        prop_assert!(empirical(train, foreign, "cohort", 900, resolution).is_err());
        let mut sorted = training.clone();
        sorted.sort_unstable();
        let center = sorted[(sorted.len()-1)/2];
        let rank = ((sorted.len()+1)*9).div_ceil(10);
        prop_assert_eq!(&report["training_median_ms"], &json!(center));
        if rank > sorted.len() {
            prop_assert_eq!(&report["candidate"], &Value::Null);
            return Ok(());
        }
        let mut deviations: Vec<_> = training.iter().map(|v| v.abs_diff(center)).collect();
        deviations.sort_unstable();
        let radius = deviations[rank-1] + resolution;
        let lo = center.saturating_sub(radius);
        let hi = center+radius;
        let c = &report["candidate"];
        prop_assert_eq!(&c["bounds_ms"], &json!({"lower":lo,"upper":hi}));
        let covered = holdout.iter().filter(|v| lo<=**v && **v<=hi).count();
        prop_assert_eq!(&c["holdout"]["covered"], &json!(covered));
        let outside: u64 = holdout.iter().map(|v| lo.saturating_sub(*v).max(v.saturating_sub(hi))).sum();
        prop_assert_eq!(&c["holdout"]["total_outside_ms"], &json!(outside));
        prop_assert_eq!(&c["holdout_total_width_ms"], &json!((hi-lo)*holdout.len() as u64));
        prop_assert_eq!(&report["status"], &json!(if covered==holdout.len() && hi-lo<60_000 {
            "CANDIDATE_NARROWER_WITH_HOLDOUT_COVERAGE"
        } else { "CANDIDATE_NOT_VALIDATED_ON_HOLDOUT" }));
    }

    #[test]
    fn interval_exactness_unknown_and_overflow(d in bounds(), ps in parents()) {
        let expected = expected_window(d, &ps);
        let typed = window(d, ps.iter().copied()).ok().map(|v| json!(v));
        let compatible = execute(json!({"op":"window","duration":d,"parents":ps})).ok();
        prop_assert_eq!(typed, expected.clone());
        prop_assert_eq!(compatible, expected);
    }

    #[test]
    fn dag_preserves_every_edge_and_rejects_cycles(tasks in dag()) {
        let expected: BTreeMap<String,BTreeSet<String>> = tasks.iter()
            .map(|(k,t)| (k.clone(), t.depends_on.iter().cloned().collect())).collect();
        let actual = dependencies(&tasks, &vec![]).unwrap();
        prop_assert_eq!(&actual, &expected);
        let seq = order(&actual,None).unwrap();
        let positions: BTreeMap<_,_> = seq.iter().enumerate().map(|(i,k)|(k,i)).collect();
        prop_assert_eq!(seq.len(), tasks.len());
        prop_assert_eq!(positions.len(), tasks.len());
        for (k,ps) in expected {
            for p in ps {
                prop_assert!(positions[&p] < positions[&k]);
            }
        }
        let keys: Vec<_> = tasks.keys().cloned().collect();
        let cycle: Vec<_> = keys.iter().enumerate().map(|(i,k)|
            (k.clone(),keys[(i+1)%keys.len()].clone())).collect();
        prop_assert!(execute(json!({"op":"graph","tasks":tasks,"serialization_edges":cycle})).is_err(), "cycle admitted");
    }

    #[test]
    fn invalid_bounds_do_not_enter_the_graph(lo in 1..=u64::MAX) {
        prop_assert!(Bounds::new(lo,Some(lo-1)).is_err());
        prop_assert!(execute(json!({"op":"graph","tasks":{"a":{"duration":{"lower":lo,"upper":lo-1}}}})).is_err(), "inverted duration admitted");
    }

    #[test]
    fn independent_jobs_match_exhaustive_optimum(jobs in prop::collection::vec(1u64..30,1..=5), workers in 1usize..=3) {
        let tasks: BTreeMap<_,_> = jobs.iter().enumerate().map(|(i,d)|
            (format!("t{i}"),json!({"duration":{"lower":d,"upper":d}}))).collect();
        let r = execute(json!({"op":"schedule","tasks":tasks,"max_workers":workers,"node_budget":50000})).unwrap();
        let exact = optimum(&jobs,&mut vec![0;workers]);
        prop_assert_eq!(&r["selected"]["window_ms"],&json!({"lower":exact,"upper":exact}));
        prop_assert_eq!(&r["optimality_proven"],&json!(true));
        let lanes = r["selected"]["lanes"].as_array().unwrap();
        let mut seen = BTreeSet::new();
        prop_assert!(lanes.len() <= workers);
        for lane in lanes {
            for task in lane.as_array().unwrap() {
                prop_assert!(seen.insert(task.as_str().unwrap()));
            }
        }
        prop_assert_eq!(seen.len(),jobs.len());
    }
}

#[test]
fn exact_integer_boundary_and_unknown() {
    let d = Bounds {
        lower: 0,
        upper: None,
    };
    let ps = [(1u64 << 53), (1u64 << 53) + 1].map(|n| Window {
        earliest_start: 0,
        latest_start: Some(0),
        earliest_finish: n,
        latest_finish: Some(n),
    });
    assert_eq!(
        execute(json!({"op":"window","duration":d,"parents":ps})).unwrap(),
        expected_window(d, &ps).unwrap()
    );
    assert_eq!(
        window(
            Bounds {
                lower: u64::MAX,
                upper: None
            },
            []
        )
        .unwrap()
        .latest_finish,
        None
    );
    for (a, b, expected) in [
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
            let r = execute(json!({"op":"window","duration":{"lower":0,"upper":null},
                "parents":[{"earliest_finish":first,"latest_finish":first},
                           {"earliest_finish":second,"latest_finish":second}]}))
            .unwrap();
            assert_eq!(r["earliest_start"], expected);
            assert!(r["latest_finish"].is_null());
        }
    }
}
