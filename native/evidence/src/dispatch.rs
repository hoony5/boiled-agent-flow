//! Pure scheduling projections. No worker creation, admission or approval.
use crate::{common::*, graph};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

// A topological reverse traversal computes exact distinct descendants.
// Dense bitsets are used within a bounded working-set budget; sparse DFS
// keeps the same result for larger graphs without a quadratic allocation.
pub fn priority(tasks: &Value) -> Result<Value> {
    let rows = graph::validated(tasks)?;
    let names: Vec<_> = rows.keys().copied().collect();
    let indices: BTreeMap<_, _> = names.iter().enumerate().map(|(i, &k)| (k, i)).collect();
    let n = names.len();
    let mut children = vec![Vec::new(); n];
    let mut indegree = vec![0usize; n];
    for (i, ds) in rows.values().enumerate() {
        for dep in ds {
            let j = indices[dep];
            children[j].push(i);
            indegree[i] += 1;
        }
    }
    let words = n.div_ceil(64);
    // Unique-path forests and functional successor graphs need no bitsets
    // or per-node DFS: each child's reachable set is disjoint at its parent.
    let counts = if indegree.iter().all(|&d| d <= 1) || children.iter().all(|ds| ds.len() <= 1) {
        let order = topology(&children, indegree)?;
        let mut counts = vec![0; n];
        for &i in order.iter().rev() {
            counts[i] = children[i].iter().map(|&j| 1 + counts[j]).sum();
        }
        counts
    } else if n.checked_mul(words).is_some_and(|v| v <= 4_194_304) {
        dense(&children, &topology(&children, indegree)?, words)
    } else {
        sparse(&children)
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
fn topology(children: &[Vec<usize>], mut indegree: Vec<usize>) -> Result<Vec<usize>> {
    let n = children.len();
    let mut ready: VecDeque<_> = indegree
        .iter()
        .enumerate()
        .filter_map(|(i, &d)| (d == 0).then_some(i))
        .collect();
    let mut order = Vec::with_capacity(n);
    while let Some(i) = ready.pop_front() {
        order.push(i);
        for &j in &children[i] {
            indegree[j] -= 1;
            if indegree[j] == 0 {
                ready.push_back(j);
            }
        }
    }
    require(order.len() == n, "dependency_cycle")?;
    Ok(order)
}
fn dense(children: &[Vec<usize>], order: &[usize], words: usize) -> Vec<usize> {
    let n = children.len();
    let mut bits = vec![0u64; n * words];
    let mut counts = vec![0; n];
    for &i in order.iter().rev() {
        for &j in &children[i] {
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
fn sparse(children: &[Vec<usize>]) -> Vec<usize> {
    let mut marks = vec![0usize; children.len()];
    let mut stack = Vec::new();
    children
        .iter()
        .enumerate()
        .map(|(i, ds)| {
            let mark = i + 1;
            stack.clear();
            for &j in ds {
                marks[j] = mark;
                stack.push(j);
            }
            let mut count = 0;
            while let Some(j) = stack.pop() {
                count += 1;
                for &child in &children[j] {
                    if marks[child] != mark {
                        marks[child] = mark;
                        stack.push(child);
                    }
                }
            }
            count
        })
        .collect()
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
