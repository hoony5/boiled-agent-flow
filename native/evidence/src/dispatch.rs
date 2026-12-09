//! Pure scheduling projections. No worker creation, admission or approval.
use crate::{common::*, graph};
use serde_json::{json, Value};
use std::collections::BTreeSet;

// A topological reverse traversal computes exact distinct descendants.
// Dense bitsets are used within a bounded working-set budget; sparse DFS
// keeps the same result for larger graphs without a quadratic allocation.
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
    let mut children = vec![Vec::new(); n];
    // Appending in topological order places ancestors before descendants.
    for &i in &order {
        for &j in &parents[i] {
            children[j].push(i);
        }
    }
    let words = n.div_ceil(64);
    // Unique-path forests and functional successor graphs need no bitsets
    // or per-node DFS: each child's reachable set is disjoint at its parent.
    let counts =
        if parents.iter().all(|ds| ds.len() <= 1) || children.iter().all(|ds| ds.len() <= 1) {
            let mut counts = vec![0; n];
            for &i in order.iter().rev() {
                counts[i] = children[i].iter().map(|&j| 1 + counts[j]).sum();
            }
            counts
        } else if n.checked_mul(words).is_some_and(|v| v <= 4_194_304) {
            dense(&children, &order, words)
        } else {
            sparse(&children, &order)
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
fn dense(children: &[Vec<usize>], order: &[usize], words: usize) -> Vec<usize> {
    let n = children.len();
    let mut bits = vec![0u64; n * words];
    let mut counts = vec![0; n];
    for &i in order.iter().rev() {
        for &j in &children[i] {
            // If this child is already reachable through a previous child,
            // its complete descendant set has already been included.
            if bits[i * words + j / 64] & (1u64 << (j % 64)) != 0 {
                continue;
            }
            let (row, child) = if i < j {
                let (left, right) = bits.split_at_mut(j * words);
                (&mut left[i * words..(i + 1) * words], &right[..words])
            } else {
                let (left, right) = bits.split_at_mut(i * words);
                (&mut right[..words], &left[j * words..(j + 1) * words])
            };
            row[j / 64] |= 1u64 << (j % 64);
            for (dst, src) in row.iter_mut().zip(child) {
                *dst |= *src;
            }
        }
        counts[i] = bits[i * words..(i + 1) * words]
            .iter()
            .map(|x| x.count_ones() as usize)
            .sum();
    }
    counts
}
fn sparse(children: &[Vec<usize>], order: &[usize]) -> Vec<usize> {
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
        counts[i] = match children[i].as_slice() {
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
    counts
}

#[cfg(test)]
mod sparse_properties {
    use super::*;
    use proptest::prelude::*;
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
            prop_assert_eq!(sparse(&children,&order),oracle);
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
            sparse(&children, &[0, 1, 2, 3, 4, 5, 6]),
            vec![4, 2, 0, 2, 1, 0, 0]
        );
        // Reorder disconnected vertices beyond the maximum reachable rank;
        // the proven suffix now stops at the last reachable vertex.
        assert_eq!(
            sparse(&children, &[0, 1, 3, 4, 6, 2, 5]),
            vec![4, 2, 0, 2, 1, 0, 0]
        );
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
