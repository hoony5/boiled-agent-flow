//! Shared typed contracts and deterministic graph primitives.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub type Result<T> = std::result::Result<T, String>;
pub type Tasks = BTreeMap<String, Task>;
pub type Edges = Vec<(String, String)>;
pub type Deps = BTreeMap<String, BTreeSet<String>>;
pub type Windows = BTreeMap<String, Window>;
pub fn require(ok: bool, reason: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(reason.into())
    }
}
pub fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or_else(|| "duration_overflow".into())
}
pub fn sum(xs: impl IntoIterator<Item = u64>) -> Result<u64> {
    xs.into_iter().try_fold(0, add)
}
pub fn valid_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub fn digest(value: &Value) -> String {
    // serde_json maps are sorted (preserve_order is not enabled). Match Python
    // canonical JSON ensure_ascii=True, including supplementary codepoints.
    let raw = serde_json::to_string(value).expect("Value serializes");
    if raw.bytes().all(|b| b < 0x7f) {
        return format!("{:x}", Sha256::digest(raw.as_bytes()));
    }
    let mut hash = Sha256::new();
    let mut start = 0;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for (i, c) in raw.char_indices().filter(|(_, c)| (*c as u32) >= 0x7f) {
        hash.update(&raw.as_bytes()[start..i]);
        let mut units = [0u16; 2];
        for &mut n in c.encode_utf16(&mut units) {
            hash.update([
                b'\\',
                b'u',
                HEX[(n >> 12) as usize],
                HEX[((n >> 8) & 15) as usize],
                HEX[((n >> 4) & 15) as usize],
                HEX[(n & 15) as usize],
            ]);
        }
        start = i + c.len_utf8();
    }
    hash.update(&raw.as_bytes()[start..]);
    format!("{:x}", hash.finalize())
}
pub fn seal(value: &mut Value, field: &str) {
    value.as_object_mut().expect("object").remove(field);
    value[field] = json!(digest(value));
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    pub lower: u64,
    pub upper: Option<u64>,
}
impl Bounds {
    pub fn new(lower: u64, upper: Option<u64>) -> Result<Self> {
        require(
            upper.is_none_or(|hi| hi >= lower),
            "invalid_duration_bounds",
        )?;
        Ok(Self { lower, upper })
    }
    pub fn unknown() -> Self {
        Self {
            lower: 0,
            upper: None,
        }
    }
    pub fn zero() -> Self {
        Self {
            lower: 0,
            upper: Some(0),
        }
    }
    pub fn validate(self) -> Result<()> {
        Self::new(self.lower, self.upper).map(|_| ())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub duration: Bounds,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub held: bool,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub earliest_start: u64,
    pub latest_start: Option<u64>,
    pub earliest_finish: u64,
    pub latest_finish: Option<u64>,
}
pub fn max_upper(xs: impl IntoIterator<Item = Option<u64>>) -> Option<u64> {
    xs.into_iter().try_fold(0, |acc, x| x.map(|v| acc.max(v)))
}
pub fn window(duration: Bounds, parents: impl IntoIterator<Item = Window>) -> Result<Window> {
    let mut lo = 0;
    let mut hi = Some(0);
    for p in parents {
        lo = lo.max(p.earliest_finish);
        hi = max_upper([hi, p.latest_finish]);
    }
    let end = match (hi, duration.upper) {
        (Some(a), Some(b)) => Some(add(a, b)?),
        _ => None,
    };
    Ok(Window {
        earliest_start: lo,
        latest_start: hi,
        earliest_finish: add(lo, duration.lower)?,
        latest_finish: end,
    })
}
pub fn mission(windows: impl IntoIterator<Item = Window>) -> Bounds {
    let mut lo = 0;
    let mut hi = Some(0);
    for w in windows {
        lo = lo.max(w.earliest_finish);
        hi = max_upper([hi, w.latest_finish]);
    }
    Bounds {
        lower: lo,
        upper: hi,
    }
}
pub fn dependencies(tasks: &Tasks, edges: &Edges) -> Result<Deps> {
    let mut deps = Deps::new();
    for (id, task) in tasks {
        task.duration.validate()?;
        require(!id.is_empty(), "invalid_task_graph")?;
        let ds: BTreeSet<_> = task.depends_on.iter().cloned().collect();
        require(
            ds.len() == task.depends_on.len() && ds.iter().all(|x| !x.is_empty()),
            "invalid_task_contract",
        )?;
        deps.insert(id.clone(), ds);
    }
    for (before, after) in edges {
        require(
            tasks.contains_key(before) && tasks.contains_key(after),
            "unknown_serialization_task",
        )?;
        deps.get_mut(after).unwrap().insert(before.clone());
    }
    require(
        deps.iter()
            .all(|(id, ds)| !ds.contains(id) && ds.iter().all(|d| tasks.contains_key(d))),
        "unknown_or_self_dependency",
    )?;
    Ok(deps)
}
pub fn followers(deps: &Deps) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<_, Vec<_>> = deps.keys().map(|k| (k.clone(), Vec::new())).collect();
    for (id, ds) in deps {
        for d in ds {
            out.get_mut(d).unwrap().push(id.clone());
        }
    }
    out
}
/// Compact lexical-index topology. Ready ordering can be evaluated more
/// than once against the same graph without rebuilding its adjacency.
pub(crate) struct Topology<'a> {
    pub(crate) names: Vec<&'a String>,
    counts: Vec<usize>,
    offsets: Vec<usize>,
    children: Vec<usize>,
}
impl<'a> Topology<'a> {
    pub(crate) fn new(deps: &'a Deps) -> Self {
        let names: Vec<_> = deps.keys().collect();
        let n = names.len();
        let indices: BTreeMap<&str, usize> = names
            .iter()
            .enumerate()
            .map(|(i, name)| (name.as_str(), i))
            .collect();
        let counts: Vec<_> = deps.values().map(BTreeSet::len).collect();
        let mut offsets = vec![0usize; n + 1];
        for parents in deps.values() {
            for parent in parents {
                offsets[indices[parent.as_str()] + 1] += 1;
            }
        }
        for i in 1..=n {
            offsets[i] += offsets[i - 1];
        }
        let mut children = vec![0usize; offsets[n]];
        let mut cursors = offsets[..n].to_vec();
        for (child, parents) in deps.values().enumerate() {
            for parent in parents {
                let slot = &mut cursors[indices[parent.as_str()]];
                children[*slot] = child;
                *slot += 1;
            }
        }
        Self {
            names,
            counts,
            offsets,
            children,
        }
    }
    pub(crate) fn successors(&self, id: usize) -> &[usize] {
        &self.children[self.offsets[id]..self.offsets[id + 1]]
    }
    pub(crate) fn parent_arrays(&self) -> (Vec<usize>, Vec<usize>) {
        let n = self.names.len();
        let mut offsets = Vec::with_capacity(n + 1);
        offsets.push(0);
        for &count in &self.counts {
            offsets.push(offsets.last().unwrap() + count);
        }
        let mut parents = vec![0; self.children.len()];
        let mut cursors = offsets[..n].to_vec();
        for id in 0..n {
            for &child in self.successors(id) {
                parents[cursors[child]] = id;
                cursors[child] += 1;
            }
        }
        (offsets, parents)
    }
    pub(crate) fn order(&self, priority: impl Fn(usize) -> u64) -> Result<Vec<usize>> {
        use std::{cmp::Reverse, collections::BinaryHeap};
        let mut counts = self.counts.clone();
        let key = |i: usize| (priority(i), Reverse(i));
        let mut ready: BinaryHeap<_> = counts
            .iter()
            .enumerate()
            .filter(|(_, count)| **count == 0)
            .map(|(i, _)| key(i))
            .collect();
        let mut result = Vec::with_capacity(self.names.len());
        while let Some((_, Reverse(i))) = ready.pop() {
            for &child in self.successors(i) {
                counts[child] -= 1;
                if counts[child] == 0 {
                    ready.push(key(child));
                }
            }
            result.push(i);
        }
        require(
            result.len() == self.names.len(),
            "trajectory_constraint_cycle",
        )?;
        Ok(result)
    }
    pub(crate) fn materialize(&self, ids: &[usize]) -> Vec<String> {
        ids.iter().map(|&i| self.names[i].clone()).collect()
    }
}
pub fn order(deps: &Deps, tails: Option<&BTreeMap<String, u64>>) -> Result<Vec<String>> {
    let graph = Topology::new(deps);
    let seq = graph.order(|i| tails.map_or(0, |t| t[graph.names[i]]))?;
    Ok(graph.materialize(&seq))
}

pub fn contract_digest(tasks: &Tasks, deps: &Deps) -> String {
    let rows: BTreeMap<_, _> = tasks
        .iter()
        .map(|(id, t)| {
            (
                id,
                json!({
                    "duration_ms": t.duration, "held": t.held, "predecessors": deps[id]
                }),
            )
        })
        .collect();
    digest(&json!(rows))
}
pub fn worker_count(workers: u64, tasks: &Tasks) -> Result<usize> {
    require(workers > 0, "invalid_worker_capacity")?;
    Ok(workers.min(tasks.len().max(1) as u64) as usize)
}
pub fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|e| format!("invalid_request: {e}"))
}

#[cfg(test)]
#[path = "common/order_tests.rs"]
mod order_tests;
