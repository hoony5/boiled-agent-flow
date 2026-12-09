//! Pure scheduling projections. No worker creation, admission or approval.
use crate::{
    common::*,
    graph::{self, Adjacency},
};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const BITSET_WORD_LIMIT: usize = 4_194_304;

// A topological reverse traversal computes exact distinct descendants.
// Reachability never crosses a weakly connected component. Large components
// use a bounded sparse attempt, then disjoint blocks of target vertices.
pub fn priority(tasks: &Value) -> Result<Value> {
    let graph::Graph {
        names,
        parents,
        order,
    } = graph::validated(tasks)?;
    let n = names.len();
    // A direct edge between every consecutive topological pair establishes
    // a total reachability order. Extra transitive edges need no bitsets.
    if order
        .windows(2)
        .all(|pair| parents[pair[1]].contains(&pair[0]))
    {
        return Ok(json!(order
            .into_iter()
            .map(|i| names[i])
            .collect::<Vec<_>>()));
    }
    let children = parents.transpose(&order);
    let counts =
        if parents.iter().all(|ds| ds.len() <= 1) || children.iter().all(|ds| ds.len() <= 1) {
            linear_counts(&children, &order)
        } else {
            component_counts(&children, &parents, &order, BITSET_WORD_LIMIT)
        };
    let mut order: Vec<_> = (0..n).collect();
    order.sort_unstable_by(|&a, &b| {
        counts[b]
            .cmp(&counts[a])
            .then_with(|| names[a].cmp(names[b]))
    });
    Ok(json!(order
        .into_iter()
        .map(|i| names[i])
        .collect::<Vec<_>>()))
}
fn linear_counts(children: &Adjacency, order: &[usize]) -> Vec<usize> {
    let mut counts = vec![0; children.len()];
    for &i in order.iter().rev() {
        counts[i] = children[i].iter().map(|&j| 1 + counts[j]).sum();
    }
    counts
}

fn component_counts(
    children: &Adjacency,
    parents: &Adjacency,
    order: &[usize],
    budget: usize,
) -> Vec<usize> {
    let n = children.len();
    let mut component = vec![usize::MAX; n];
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut stack = Vec::new();
    for &root in order {
        if component[root] != usize::MAX || (parents[root].is_empty() && children[root].is_empty())
        {
            continue;
        }
        let id = groups.len();
        let mut size = 0;
        component[root] = id;
        stack.push(root);
        while let Some(i) = stack.pop() {
            size += 1;
            for &j in parents[i].iter().chain(&children[i]) {
                if component[j] == usize::MAX {
                    component[j] = id;
                    stack.push(j);
                }
            }
        }
        if size == n {
            return connected_counts(children, order, budget);
        }
        groups.push(Vec::with_capacity(size));
    }
    for &i in order {
        if component[i] != usize::MAX {
            groups[component[i]].push(i);
        }
    }
    let mut counts = vec![0; n];
    let mut local = vec![0; n];
    for nodes in groups {
        if nodes.iter().all(|&i| parents[i].len() <= 1)
            || nodes.iter().all(|&i| children[i].len() <= 1)
        {
            for &i in nodes.iter().rev() {
                counts[i] = children[i].iter().map(|&j| 1 + counts[j]).sum();
            }
            continue;
        }
        // Compact component-local indices are also in topological order.
        for (index, &i) in nodes.iter().enumerate() {
            local[i] = index;
        }
        let edges =
            Adjacency::from_rows(nodes.iter().map(|&i| children[i].iter().map(|&j| local[j])));
        let topology: Vec<_> = (0..nodes.len()).collect();
        for (i, count) in nodes
            .into_iter()
            .zip(connected_counts(&edges, &topology, budget))
        {
            counts[i] = count;
        }
    }
    counts
}

fn connected_counts(children: &Adjacency, order: &[usize], budget: usize) -> Vec<usize> {
    let n = children.len();
    if n == 0 {
        return vec![];
    }
    let words = n.div_ceil(64);
    let width = budget / n;
    if width >= words && words <= 16 {
        return bitsets(children, order, words);
    }
    // A cheap exact sparse attempt keeps the proven suffix fast path. Bound
    // its traversal work, not the resulting descendant counts.
    let work = children
        .iter()
        .fold(n, |sum, ds| sum.saturating_add(ds.len()))
        .saturating_mul(8);
    if width > 0 {
        if let Some(counts) = sparse(children, order, Some(work)) {
            return counts;
        }
        // Keep the dense case when it fits, otherwise use at most 4096
        // target bits per row. Both paths respect the word budget.
        return bitsets(
            children,
            order,
            if width >= words { words } else { width.min(64) },
        );
    }
    // One word per vertex cannot fit. Retain the exact linear-space fallback
    // for direct Rust callers outside the bounded CLI request size.
    sparse(children, order, None).expect("unlimited traversal")
}

// Each block represents disjoint target IDs. A row contains only reachable
// targets in the current block, never the source vertex itself. Summing
// popcounts therefore counts distinct descendants exactly.
fn bitsets(children: &Adjacency, order: &[usize], width: usize) -> Vec<usize> {
    let n = children.len();
    let total = n.div_ceil(64);
    let mut counts = vec![0; n];
    let mut rank = vec![0; n];
    for (r, &i) in order.iter().enumerate() {
        rank[i] = r;
    }
    // Rows and target bits share topological coordinates. A vertex cannot
    // reach any earlier vertex: skip blocks and word prefixes that cannot
    // contribute, independently of the original task identifier order.
    let mut bits = vec![0u64; n * width];
    for first in (0..total).step_by(width) {
        let words = width.min(total - first);
        let upper = ((first + words) * 64).min(n);
        let active = upper.saturating_sub(1);
        let bits = &mut bits[..active * words];
        if first != 0 {
            bits.fill(0);
        }
        for r in (0..active).rev() {
            let i = order[r];
            let start_word = (r / 64).saturating_sub(first);
            for &j in &children[i] {
                let child_rank = rank[j];
                if child_rank >= upper {
                    continue;
                }
                let child_word = child_rank / 64;
                let word = child_word.wrapping_sub(first);
                let mask = 1u64 << (child_rank % 64);
                if word < words && bits[r * words + word] & mask != 0 {
                    continue;
                }
                if child_rank == active {
                    // Last target: its row has no descendants in this block.
                    if word < words {
                        bits[r * words + word] |= mask;
                    }
                    continue;
                }
                let (left, right) = bits.split_at_mut(child_rank * words);
                let row = &mut left[r * words..(r + 1) * words];
                let child = &right[..words];
                if word < words {
                    row[word] |= mask;
                }
                let from = child_word.saturating_sub(first);
                for (dst, src) in row[from..].iter_mut().zip(&child[from..]) {
                    *dst |= *src;
                }
            }
            counts[i] += bits[r * words + start_word..(r + 1) * words]
                .iter()
                .map(|x| x.count_ones() as usize)
                .sum::<usize>();
        }
    }
    counts
}

fn sparse(children: &Adjacency, order: &[usize], mut work: Option<usize>) -> Option<Vec<usize>> {
    let mut counts = vec![0usize; children.len()];
    let mut rank = vec![0usize; children.len()];
    for (position, &node) in order.iter().enumerate() {
        rank[node] = position;
    }
    // Inclusive maximum reachable topological position, including self.
    let mut last = rank.clone();
    let mut marks = vec![0usize; children.len()];
    let mut stack = Vec::new();
    for &i in order.iter().rev() {
        let end = children[i]
            .iter()
            .map(|&j| last[j])
            .max()
            .unwrap_or(rank[i]);
        last[i] = end;
        counts[i] = match &children[i] {
            [] => 0,
            [j] => 1 + counts[*j],
            ds => {
                // All descendants of j are strictly later than j and at
                // most end. Equality proves every position in [rank[j],end]
                // is reachable through j. Count that entire suffix once.
                let cut = ds
                    .iter()
                    .copied()
                    .filter(|&j| counts[j] == end - rank[j])
                    .map(|j| rank[j])
                    .min()
                    .unwrap_or(end + 1);
                let mark = i + 1;
                stack.clear();
                for &j in ds.iter().filter(|&&j| rank[j] < cut) {
                    marks[j] = mark;
                    stack.push(j);
                }
                let mut count = end + 1 - cut;
                while let Some(j) = stack.pop() {
                    if let Some(left) = &mut work {
                        *left = left.checked_sub(1 + children[j].len())?;
                    }
                    count += 1;
                    for &child in &children[j] {
                        if rank[child] < cut && marks[child] != mark {
                            marks[child] = mark;
                            stack.push(child);
                        }
                    }
                }
                count
            }
        };
    }
    Some(counts)
}

#[cfg(test)]
mod sparse_properties {
    use super::*;
    use proptest::prelude::*;

    fn compact(rows: &[Vec<usize>]) -> Adjacency {
        Adjacency::from_rows(rows.iter().map(|r| r.iter().copied()))
    }
    proptest! {
        #[test]
        fn sparse_reuse_preserves_exact_reachability(
            n in 1usize..25,
            mask in prop::collection::vec(any::<bool>(), 625),
            labels in prop::collection::vec(any::<u32>(),25)
        ) {
            let mut order: Vec<_> = (0..n).collect();
            order.sort_by_key(|&i| (labels[i],i));
            let mut children = vec![vec![];n];
            let mut reach = vec![vec![false;n];n];
            for a in 0..n {
                for b in a+1..n {
                    if mask[a*25+b] {
                        children[order[a]].push(order[b]);
                        reach[order[a]][order[b]]=true;
                    }
                }
            }
            for k in 0..n {
                for i in 0..n {
                    for j in 0..n {
                        reach[i][j] |= reach[i][k] && reach[k][j];
                    }
                }
            }
            let oracle: Vec<_> = reach.iter().map(|row|row.iter().filter(|&&x|x).count()).collect();
            prop_assert_eq!(&sparse(&compact(&children),&order,None).unwrap(),&oracle);
            prop_assert_eq!(&bitsets(&compact(&children),&order,1),&oracle);
            let mut parents = vec![vec![];n];
            for (i,ds) in children.iter().enumerate() {
                for &j in ds { parents[j].push(i); }
            }
            prop_assert_eq!(component_counts(&compact(&children),&compact(&parents),&order,n),oracle);
        }
    }

    #[test]
    fn suffix_reuse_does_not_count_unrelated_vertices() {
        // Interleaved, unrelated vertices make the topological interval
        // larger than the reachable set. A count alone must not fill gaps.
        let children = vec![
            vec![1, 3],
            vec![4],
            vec![],
            vec![4],
            vec![6],
            vec![],
            vec![],
        ];
        assert_eq!(
            sparse(&compact(&children), &[0, 1, 2, 3, 4, 5, 6], None).unwrap(),
            vec![4, 2, 0, 2, 1, 0, 0]
        );
        // Reorder disconnected vertices beyond the maximum reachable rank;
        // the proven suffix now stops at the last reachable vertex.
        assert_eq!(
            sparse(&compact(&children), &[0, 1, 3, 4, 6, 2, 5], None).unwrap(),
            vec![4, 2, 0, 2, 1, 0, 0]
        );
    }

    // Independent per-source traversal, deliberately not using bitsets,
    // rank intervals, components or accumulated successor counts.
    fn dfs_oracle(children: &[Vec<usize>]) -> Vec<usize> {
        (0..children.len())
            .map(|root| {
                let mut seen = BTreeSet::new();
                let mut pending = children[root].clone();
                while let Some(i) = pending.pop() {
                    if seen.insert(i) {
                        pending.extend(&children[i]);
                    }
                }
                seen.len()
            })
            .collect()
    }

    proptest! {
        #[test]
        fn disjoint_target_blocks_match_independent_traversal(
            n in 65usize..150,
            links in prop::collection::vec((0usize..150,0usize..150), 0..600),
            labels in prop::collection::vec(any::<u32>(),150)
        ) {
            let mut order:Vec<_>=(0..n).collect();
            order.sort_by_key(|&i|(labels[i],i));
            let mut children=vec![vec![];n];
            let mut parents=vec![vec![];n];
            for (a,b) in links {
                let (a,b)=(a%n,b%n);
                if a<b && !children[order[a]].contains(&order[b]) {
                    children[order[a]].push(order[b]);
                    parents[order[b]].push(order[a]);
                }
            }
            let oracle=dfs_oracle(&children);
            for width in [1,2,n.div_ceil(64)] {
                prop_assert_eq!(&bitsets(&compact(&children),&order,width),&oracle);
            }
            prop_assert_eq!(component_counts(&compact(&children),&compact(&parents),&order,n),oracle);
        }
    }

    #[test]
    fn exhausted_sparse_work_uses_exact_bounded_blocks() {
        let n = 300;
        let mut children = vec![vec![]; n];
        // Interleaved diamond chains share a sink but otherwise cannot
        // reach one another. Contiguous suffix reuse cannot cover them.
        for i in 1..(n - 1) / 2 {
            let ps = if i % 3 == 0 {
                vec![i - 1, i - 2, i - 3]
            } else if i % 3 == 1 {
                vec![i - 1]
            } else {
                vec![i - 2]
            };
            for lane in 0..2 {
                for &p in &ps {
                    children[2 * p + lane].push(2 * i + lane);
                }
            }
        }
        for lane in 0..2 {
            children[2 * ((n - 1) / 2 - 1) + lane].push(n - 1);
        }
        let order: Vec<_> = (0..n).collect();
        let oracle = dfs_oracle(&children);
        let work = 8 * (n + children.iter().map(Vec::len).sum::<usize>());
        assert!(sparse(&compact(&children), &order, Some(work)).is_none());
        assert_eq!(connected_counts(&compact(&children), &order, n), oracle);
        assert_eq!(connected_counts(&compact(&children), &order, n - 1), oracle);
    }
}
pub fn occupancy(rows: &[Value], actors: &[String]) -> Result<Value> {
    let mut active = Vec::new();
    let mut owners = BTreeSet::new();
    let mut unknown = 0usize;
    for row in rows {
        if row["status"] != "running" || row["queue_status"] == "done" {
            continue;
        }
        active.push(fields(row, "task")?);
        match row["owner"].as_str() {
            Some(s) => {
                owners.insert(s);
            }
            None => unknown += 1,
        }
    }
    let available: Vec<_> = actors
        .iter()
        .filter(|s| !owners.contains(s.as_str()))
        .skip(unknown)
        .collect();
    Ok(json!({"active":active,"available":available}))
}
