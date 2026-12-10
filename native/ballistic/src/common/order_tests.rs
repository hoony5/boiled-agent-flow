use super::*;
use proptest::prelude::*;

fn graph(n: usize, links: &[(usize, usize)]) -> Deps {
    let names: Vec<_> = (0..n).map(|i| format!("task-{:06}", n - i)).collect();
    let mut deps: Deps = names
        .iter()
        .cloned()
        .map(|name| (name, BTreeSet::new()))
        .collect();
    for &(a, b) in links {
        let (a, b) = (a % n, b % n);
        if a < b {
            deps.get_mut(&names[b]).unwrap().insert(names[a].clone());
        }
    }
    deps
}

proptest! {
    #[test]
    fn indexed_order_preserves_legacy_priority_and_cycles(
        n in 1usize..100,
        links in prop::collection::vec((0usize..100,0usize..100),0..1000),
        weights in prop::collection::vec(any::<u64>(),100),
        cycle in any::<bool>(),
    ) {
        let mut deps=graph(n,&links);
        if cycle {
            let first=deps.keys().next().unwrap().clone();
            let last=deps.keys().next_back().unwrap().clone();
            deps.get_mut(&first).unwrap().insert(last.clone());
            deps.get_mut(&last).unwrap().insert(first);
        }
        let tails=deps.keys().cloned().zip(weights).collect();
        for priority in [None,Some(&tails)] {
            prop_assert_eq!(order(&deps,priority),legacy_order(&deps,priority));
        }
    }
}

fn stats(mut samples: Vec<f64>) -> Value {
    samples.sort_by(f64::total_cmp);
    json!({"p50_ms":samples[samples.len()/2],"p95_ms":samples[(samples.len()*95).div_ceil(100)-1],"samples_ms":samples})
}
#[test]
#[ignore = "manual topological sort benchmark"]
fn indexed_order_comparison() {
    use std::time::Instant;
    let mut cases = vec![];
    for (n, shape) in [(10_000usize, "chain"), (10_000, "wide"), (50_000, "joined")] {
        let edges: Vec<_> = (1..n)
            .flat_map(|i| match shape {
                "chain" => vec![(i - 1, i)],
                "wide" => vec![(0, i)],
                _ => vec![(i - 1, i), (i.saturating_sub(7), i), (i / 2, i)],
            })
            .collect();
        let deps = graph(n, &edges);
        let tails: BTreeMap<_, _> = deps
            .keys()
            .enumerate()
            .map(|(i, k)| (k.clone(), (i % 17) as u64))
            .collect();
        for priority in [None, Some(&tails)] {
            let expected = legacy_order(&deps, priority).unwrap();
            let mut times = [vec![], vec![]];
            for i in 0..13 {
                for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                    let t = Instant::now();
                    let got = if arm == 0 {
                        legacy_order(&deps, priority)
                    } else {
                        order(&deps, priority)
                    }
                    .unwrap();
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    assert_eq!(got, expected);
                    if i >= 2 {
                        times[arm].push(ms);
                    }
                }
            }
            let [before, after] = times;
            cases.push(json!({"tasks":n,"shape":shape,"priority":priority.is_some(),
                "edges":deps.values().map(BTreeSet::len).sum::<usize>(),"before":stats(before),"after":stats(after)}));
        }
    }
    println!(
        "BALLISTIC_INDEXED_ORDER={}",
        json!({"pairs":11,"warmups":2,"cases":cases})
    );
}

fn legacy_order(deps: &Deps, tails: Option<&BTreeMap<String, u64>>) -> Result<Vec<String>> {
    let f = followers(deps);
    let mut counts: BTreeMap<_, _> = deps.iter().map(|(k, v)| (k.clone(), v.len())).collect();
    let key = |id: &str| (std::cmp::Reverse(tails.map_or(0, |t| t[id])), id.to_owned());
    let mut ready: BTreeSet<_> = counts
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(id, _)| key(id))
        .collect();
    let mut result = Vec::with_capacity(deps.len());
    while let Some((_, id)) = ready.pop_first() {
        for child in &f[&id] {
            let n = counts.get_mut(child).unwrap();
            *n -= 1;
            if *n == 0 {
                ready.insert(key(child));
            }
        }
        result.push(id);
    }
    require(result.len() == deps.len(), "trajectory_constraint_cycle")?;
    Ok(result)
}
