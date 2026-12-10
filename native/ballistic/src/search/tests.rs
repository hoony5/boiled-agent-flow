use super::*;
use proptest::prelude::*;

// Independent traversal of the previous string-keyed algorithm. Keep it
// test-only to compare node budgets, tie order and lane witnesses exactly.
mod legacy;
fn signature(r: SearchResult) -> (Option<Lanes>, u64, u64, bool, u64, bool, u64) {
    (
        r.lanes,
        r.lower,
        r.upper,
        r.proven,
        r.nodes,
        r.attempted,
        r.budget,
    )
}
fn graph(durations: &[u64], mask: &[bool]) -> (Deps, BTreeMap<String, u64>, Vec<String>) {
    let names: Vec<_> = (0..durations.len())
        .map(|i| format!("t{:02}", durations.len() - i))
        .collect();
    let deps: Deps = (0..names.len())
        .map(|i| {
            (
                names[i].clone(),
                (0..i)
                    .filter(|&j| mask[i * 9 + j])
                    .map(|j| names[j].clone())
                    .collect(),
            )
        })
        .collect();
    let times = names
        .iter()
        .cloned()
        .zip(durations.iter().copied())
        .collect();
    (deps, times, names)
}
proptest! {
    #[test]
    fn indexed_dfs_preserves_legacy_nodes_and_witness(
        durations in prop::collection::vec(0u64..25,1..10),
        mask in prop::collection::vec(any::<bool>(),81),
        workers in 1usize..10,
        budget in 0u64..250,
    ) {
        let (deps,times,order)=graph(&durations,&mask);
        let workers=workers.min(durations.len());
        let best=durations.iter().sum();
        let old=legacy::improve(&deps,&times,&order,workers,best,budget).map(signature);
        let new=improve(&deps,&times,&order,workers,best,budget).map(signature);
        prop_assert_eq!(old,new);
    }
}
#[test]
fn exhausted_search_keeps_exact_budget() {
    let (deps, times, order) = graph(&[9; 9], &[false; 81]);
    let old = legacy::improve(&deps, &times, &order, 4, 27, MAX_NODES).unwrap();
    assert_eq!(old.nodes, MAX_NODES);
    let new = improve(&deps, &times, &order, 4, 27, MAX_NODES).unwrap();
    assert_eq!(signature(old), signature(new));
}
#[test]
#[ignore = "manual exact-search benchmark"]
fn indexed_dfs_comparison() {
    use serde_json::json;
    use std::time::Instant;
    let mut cases = Vec::new();
    for (label, durations, workers, best, budget) in [
        ("equal_jobs_budget", [9; 9], 4, 27, MAX_NODES),
        (
            "mixed_jobs_budget",
            [3, 4, 5, 7, 8, 9, 10, 11, 12],
            3,
            25,
            MAX_NODES,
        ),
        (
            "small_node_budget",
            [3, 4, 5, 7, 8, 9, 10, 11, 12],
            3,
            25,
            100,
        ),
    ] {
        let (deps, times, order) = graph(&durations, &[false; 81]);
        let expected =
            signature(legacy::improve(&deps, &times, &order, workers, best, budget).unwrap());
        let mut samples = [vec![], vec![]];
        for i in 0..23 {
            for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                let t = Instant::now();
                let r = if arm == 0 {
                    legacy::improve(&deps, &times, &order, workers, best, budget)
                } else {
                    improve(&deps, &times, &order, workers, best, budget)
                }
                .unwrap();
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(signature(r), expected);
                if i >= 2 {
                    samples[arm].push(ms);
                }
            }
        }
        let [before, after] = samples.map(|mut v| {
            v.sort_by(f64::total_cmp);
            json!({"p50_ms":v[v.len()/2],"p95_ms":v[(v.len()*95).div_ceil(100)-1],"samples_ms":v})
        });
        cases.push(json!({"case":label,"nodes":expected.4,"before":before,"after":after}));
    }
    println!(
        "BALLISTIC_INDEXED_DFS={}",
        json!({"warmups":2,"pairs":21,"cases":cases})
    );
}
