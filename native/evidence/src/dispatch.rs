//! Pure scheduling projections. No worker creation, admission or approval.
use crate::{common::*, graph};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

// A topological reverse traversal computes exact distinct descendants.
// Dense bitsets are used within a bounded working-set budget; sparse DFS
// keeps the same result for larger graphs without a quadratic allocation.
pub fn priority(tasks: &Value) -> Result<Value> {
    graph::validate(tasks)?;
    let rows = tasks.as_object().ok_or("invalid_task_graph")?;
    let names: Vec<_> = rows.keys().collect();
    let indices: BTreeMap<_, _> = names
        .iter()
        .enumerate()
        .map(|(i, k)| (k.as_str(), i))
        .collect();
    let n = names.len();
    let mut children = vec![Vec::new(); n];
    let mut indegree = vec![0usize; n];
    for (i, name) in names.iter().enumerate() {
        for dep in rows[*name]["depends_on"].as_array().unwrap() {
            let j = indices[dep.as_str().unwrap()];
            children[j].push(i);
            indegree[i] += 1;
        }
    }
    let words = n.div_ceil(64);
    let counts = if n.checked_mul(words).is_some_and(|v| v <= 4_194_304) {
        dense(&children, indegree, words)?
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
fn dense(children: &[Vec<usize>], mut indegree: Vec<usize>, words: usize) -> Result<Vec<usize>> {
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
    let mut bits = vec![0u64; n * words];
    let mut counts = vec![0; n];
    for &i in order.iter().rev() {
        for &j in &children[i] {
            bits[i * words + j / 64] |= 1u64 << (j % 64);
            for k in 0..words {
                let v = bits[j * words + k];
                bits[i * words + k] |= v;
            }
        }
        counts[i] = bits[i * words..(i + 1) * words]
            .iter()
            .map(|x| x.count_ones() as usize)
            .sum();
    }
    Ok(counts)
}
fn sparse(children: &[Vec<usize>]) -> Vec<usize> {
    let mut marks = vec![0usize; children.len()];
    children
        .iter()
        .enumerate()
        .map(|(i, ds)| {
            let mark = i + 1;
            let mut stack = ds.clone();
            let mut count = 0;
            while let Some(j) = stack.pop() {
                if marks[j] != mark {
                    marks[j] = mark;
                    count += 1;
                    stack.extend(&children[j]);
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
