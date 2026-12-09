use boiled_evidence_core::dispatch;
use proptest::prelude::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn graph(n: usize, edges: &[(usize, usize)]) -> Value {
    let mut dependencies = vec![Vec::new(); n];
    for &(a, b) in edges {
        dependencies[b].push(format!("t{a:05}"));
    }
    json!(dependencies
        .into_iter()
        .enumerate()
        .map(|(i, deps)| (format!("t{i:05}"), json!({"depends_on":deps})))
        .collect::<BTreeMap<_, _>>())
}

fn oracle(n: usize, edges: &[(usize, usize)]) -> Value {
    let mut reach = vec![vec![false; n]; n];
    for &(a, b) in edges {
        reach[a][b] = true;
    }
    for k in 0..n {
        for i in 0..n {
            for j in 0..n {
                reach[i][j] |= reach[i][k] && reach[k][j];
            }
        }
    }
    let mut order: Vec<_> = (0..n).collect();
    order.sort_by_key(|&i| {
        (
            std::cmp::Reverse(reach[i].iter().filter(|&&v| v).count()),
            i,
        )
    });
    json!(order
        .into_iter()
        .map(|i| format!("t{i:05}"))
        .collect::<Vec<_>>())
}

proptest! {
    #[test]
    fn dispatch_matches_transitive_closure(n in 1usize..12, mask in prop::collection::vec(any::<bool>(), 144)) {
        let edges = (0..n).flat_map(|a| (a+1..n).map(move |b| (a,b)))
            .filter(|&(a,b)| mask[a*12+b]).collect::<Vec<_>>();
        prop_assert_eq!(dispatch::priority(&graph(n,&edges)).unwrap(), oracle(n,&edges));
        // Unique predecessor/successor graphs exercise the linear fast path.
        for unique_predecessor in [true,false] {
            let mut used = vec![false;n];
            let filtered: Vec<_> = edges.iter().copied().filter(|&(a,b)| {
                let i = if unique_predecessor {b} else {a};
                let previous = used[i];
                used[i] = true;
                !previous
            }).collect();
            prop_assert_eq!(dispatch::priority(&graph(n,&filtered)).unwrap(),oracle(n,&filtered));
        }
    }

    #[test]
    fn arbitrary_topological_labels_match_closure(
        n in 2usize..12,
        mask in prop::collection::vec(any::<bool>(), 144),
        priorities in prop::collection::vec(any::<u32>(), 12)
    ) {
        let mut perm: Vec<_> = (0..n).collect();
        perm.sort_by_key(|&i| (priorities[i], i));
        let edges: Vec<_> = (0..n).flat_map(|a| (a+1..n).map(move |b|(a,b)))
            .filter(|&(a,b)| mask[a*12+b])
            .map(|(a,b)|(perm[a],perm[b])).collect();
        prop_assert_eq!(dispatch::priority(&graph(n,&edges)).unwrap(), oracle(n,&edges));
        // Redundant edges on a complete reachability order must not change
        // that order, even when identifier order differs from topology.
        let mut total = edges;
        for pair in perm.windows(2) {
            let edge = (pair[0],pair[1]);
            if !total.contains(&edge) {total.push(edge);}
        }
        prop_assert_eq!(dispatch::priority(&graph(n,&total)).unwrap(), oracle(n,&total));
    }
}

#[test]
fn validation_errors_keep_their_original_precedence() {
    use boiled_evidence_core::graph::validate;
    for (tasks, expected) in [
        (
            json!({"a":{"depends_on":["outside"]},"b":{"depends_on":["a","a"]}}),
            "duplicate_dependency:b",
        ),
        (
            json!({"a":{"depends_on":["outside","outside"]}}),
            "duplicate_dependency:a",
        ),
        (
            json!({"a":{"depends_on":["a"]},"b":{"depends_on":["BAD"]}}),
            "invalid_identifier:dependency_id",
        ),
        (
            json!({"a":{"depends_on":["outside"]},"b":{"depends_on":["b"]}}),
            "unknown_or_self_dependency:a",
        ),
        (
            json!({"a":{"depends_on":["c"]},"b":{"depends_on":["a"]},"c":{"depends_on":["b"]}}),
            "dependency_cycle:a",
        ),
    ] {
        assert_eq!(validate(&tasks).unwrap_err(), expected);
        assert_eq!(dispatch::priority(&tasks).unwrap_err(), expected);
    }
}

#[test]
fn sparse_fallback_counts_shared_descendants_once() {
    // Force the sparse branch without quadratic reachability storage.
    let n = 17_000;
    let edges = [
        (0, 1),
        (0, 2),
        (1, 3),
        (2, 3),
        (4, 5),
        (4, 6),
        (4, 7),
        (4, 8),
    ];
    let result = dispatch::priority(&graph(n, &edges)).unwrap();
    assert_eq!(result.as_array().unwrap().len(), n);
    assert_eq!(result[0], "t00004");
    assert_eq!(result[1], "t00000");
    assert_eq!(result[2], "t00001");
    assert_eq!(result[3], "t00002");
}

#[test]
fn long_sparse_tail_reuses_descendants_after_a_diamond() {
    let n = 18_000;
    let mut edges = vec![(0, 1), (0, 2), (1, 3), (2, 3)];
    edges.extend((3..n - 1).map(|i| (i, i + 1)));
    let expected: Vec<_> = (0..n).map(|i| format!("t{i:05}")).collect();
    assert_eq!(
        dispatch::priority(&graph(n, &edges)).unwrap(),
        json!(expected)
    );
}

#[test]
fn interleaved_components_and_shared_sink_keep_exact_priority() {
    // Each lane contains 2833 diamonds with a final join. Joining only
    // their sinks makes the graph weakly connected but leaves the two
    // descendant sets interleaved in topological ID order.
    let m = 8500;
    let n = 2 * m;
    let mut edges = Vec::new();
    for i in 1..m {
        let ps = match i % 3 {
            0 => vec![i - 1, i - 2, i - 3],
            1 => vec![i - 1],
            _ => vec![i - 2],
        };
        for lane in 0..2 {
            edges.extend(ps.iter().map(|&p| (2 * p + lane, 2 * i + lane)));
        }
    }
    for joined in [false, true] {
        let mut input = edges.clone();
        if joined {
            input.extend([(n - 2, n), (n - 1, n)]);
        }
        let total = n + usize::from(joined);
        // Closed-form counts from the diamond construction, independent
        // of the production traversal or bitset representation.
        let count = |v: usize| {
            if v == n {
                0
            } else {
                let i = v / 2;
                m - i - 1 - usize::from(i % 3 == 1) + usize::from(joined)
            }
        };
        let mut expected: Vec<_> = (0..total).collect();
        expected.sort_unstable_by_key(|&v| (std::cmp::Reverse(count(v)), v));
        let expected: Vec<_> = expected.into_iter().map(|i| format!("t{i:05}")).collect();
        assert_eq!(
            dispatch::priority(&graph(total, &input)).unwrap(),
            json!(expected)
        );
    }
}
