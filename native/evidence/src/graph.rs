//! Iterative dependency validation, with no scheduler or execution effects.
use crate::common::*;
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};
static ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[a-z][a-z0-9_-]{0,63}|[a-z][a-z0-9]{1,2}-[A-Z][A-Z0-9]{1,3}-(?:00[1-9]|0[1-9][0-9]|[1-9][0-9]{2,}))\z").unwrap()
});
// Compact indexed rows: one contiguous edge allocation, and one range per
// vertex. Ranges rather than prefix offsets also preserve the original JSON
// map's validation order if a caller enables insertion-ordered maps.
pub(crate) struct Adjacency {
    rows: Vec<std::ops::Range<usize>>,
    edges: Vec<usize>,
}

impl Adjacency {
    fn empty(n: usize) -> Self {
        Self {
            rows: vec![0..0; n],
            edges: Vec::new(),
        }
    }

    pub(crate) fn from_rows<I, R>(rows: I) -> Self
    where
        I: IntoIterator<Item = R>,
        R: IntoIterator<Item = usize>,
    {
        let rows = rows.into_iter();
        let mut result = Self {
            rows: Vec::with_capacity(rows.size_hint().0),
            edges: Vec::new(),
        };
        for row in rows {
            let start = result.edges.len();
            result.edges.extend(row);
            result.rows.push(start..result.edges.len());
        }
        result
    }

    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &[usize]> + '_ {
        self.rows.iter().map(|r| &self.edges[r.clone()])
    }

    // Fill each reverse row in the caller's order without allocating a
    // separate vector or cursor table for every vertex.
    pub(crate) fn transpose(&self, order: &[usize]) -> Self {
        let mut result = Self::empty(self.len());
        for &j in &self.edges {
            result.rows[j].end += 1;
        }
        let mut end = 0;
        for row in &mut result.rows {
            let degree = row.end;
            *row = end..end;
            end += degree;
        }
        result.edges.resize(end, 0);
        for &i in order {
            for &j in &self[i] {
                let row = &mut result.rows[j];
                result.edges[row.end] = i;
                row.end += 1;
            }
        }
        result
    }
}

impl std::ops::Index<usize> for Adjacency {
    type Output = [usize];

    fn index(&self, i: usize) -> &Self::Output {
        &self.edges[self.rows[i].clone()]
    }
}

pub(crate) struct Graph<'a> {
    pub names: Vec<&'a str>,
    pub parents: Adjacency,
    pub order: Vec<usize>,
}
fn id(s: &str, label: &str) -> Result<()> {
    if s.len() <= 64 && ID.is_match(s) {
        Ok(())
    } else {
        Err(format!("invalid_identifier:{label}"))
    }
}
pub fn validate(tasks: &Value) -> Result<()> {
    validated(tasks).map(|_| ())
}
pub(crate) fn validated(tasks: &Value) -> Result<Graph<'_>> {
    let rows = tasks.as_object().ok_or("invalid_task_graph")?;
    let mut names: Vec<_> = rows.keys().map(String::as_str).collect();
    names.sort_unstable();
    let n = names.len();
    let mut parents = Adjacency::empty(n);
    let mut seen = vec![usize::MAX; n];
    let mut invalid: Option<usize> = None;
    for (position, (tid, task)) in rows.iter().enumerate() {
        id(tid, "task_id")?;
        let index = if names[position] == tid.as_str() {
            position
        } else {
            names.binary_search(&tid.as_str()).unwrap()
        };
        let deps = task["depends_on"]
            .as_array()
            .ok_or_else(|| format!("invalid_task_dependencies:{tid}"))?;
        let start = parents.edges.len();
        // Preserve validation precedence: malformed/duplicate IDs precede
        // the later unknown/self-dependency check, even on different rows.
        let mut unknown = BTreeSet::new();
        for dep in deps {
            let dep = dep.as_str().ok_or("invalid_identifier:dependency_id")?;
            id(dep, "dependency_id")?;
            let duplicate = match names.binary_search(&dep) {
                Ok(p) => {
                    let duplicate = seen[p] == index;
                    seen[p] = index;
                    parents.edges.push(p);
                    if p == index {
                        invalid = Some(invalid.map_or(index, |i| i.min(index)));
                    }
                    duplicate
                }
                Err(_) => {
                    invalid = Some(invalid.map_or(index, |i| i.min(index)));
                    !unknown.insert(dep)
                }
            };
            if duplicate {
                return Err(format!("duplicate_dependency:{tid}"));
            }
        }
        parents.rows[index] = start..parents.edges.len();
    }
    if let Some(index) = invalid {
        return Err(format!("unknown_or_self_dependency:{}", names[index]));
    }
    let mut marks = vec![0u8; n];
    let mut stack = Vec::new();
    let mut order = Vec::with_capacity(n);
    for root in 0..n {
        if marks[root] != 0 {
            continue;
        }
        stack.push((root, 0));
        marks[root] = 1;
        while let Some((tid, offset)) = stack.last_mut() {
            let ds = &parents[*tid];
            if *offset == ds.len() {
                marks[*tid] = 2;
                order.push(*tid);
                stack.pop();
                continue;
            }
            let dep = ds[*offset];
            *offset += 1;
            match marks[dep] {
                1 => return Err(format!("dependency_cycle:{}", names[dep])),
                2 => {}
                _ => {
                    marks[dep] = 1;
                    stack.push((dep, 0));
                }
            }
        }
    }
    Ok(Graph {
        names,
        parents,
        order,
    })
}

// A delegation partitions its known task dependencies, not its authority.
// External dependencies remain explicit and require host-verified evidence.
pub fn partition(tasks: &Value) -> Result<Value> {
    let rows = tasks.as_object().ok_or("invalid_task_graph")?;
    let mut out = serde_json::Map::new();
    for (tid, deps) in rows {
        id(tid, "task_id")?;
        let ds = deps.as_array().ok_or("invalid_task_dependencies")?;
        let (mut local, mut external) = (Vec::new(), Vec::new());
        for dep in ds {
            let d = dep.as_str().ok_or("invalid_identifier:dependency_id")?;
            id(d, "dependency_id")?;
            if rows.contains_key(d) {
                local.push(dep.clone());
            } else {
                external.push(dep.clone());
            }
        }
        out.insert(
            tid.clone(),
            serde_json::json!({"internal":local,"external":external}),
        );
    }
    Ok(Value::Object(out))
}
fn deferred(row: &Value) -> Result<bool> {
    match row.get("verification_phase") {
        None => Ok(false),
        Some(v) => match v.as_str() {
            Some("functional" | "integration") => Ok(false),
            Some("real_usage" | "secondary") => Ok(true),
            _ => Err("verification_phase_invalid".into()),
        },
    }
}
// Ordered validation of the host's prepared phase schedule. A phase result
// is neither permission to execute nor a pass for deferred acceptance.
pub fn verification_schedule(tasks: &[Value]) -> Result<()> {
    let mut phases = BTreeMap::new();
    for task in tasks {
        let key = fields(task, "id")?;
        id(key, "task_id")?;
        require(
            phases.insert(key, deferred(task)?).is_none(),
            "duplicate_task_id",
        )?;
    }
    for task in tasks {
        let key = fields(task, "id")?;
        let deps = task["depends_on"]
            .as_array()
            .ok_or("invalid_task_dependencies")?;
        for dep in deps {
            let name = dep.as_str().ok_or("invalid_identifier:dependency_id")?;
            let late = *phases.get(name).ok_or("unknown_verification_dependency")?;
            require(
                phases[key] || !late,
                &format!("verification_deferred_blocks_development:{key}"),
            )?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod schedule_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn partition_retains_external_dependencies_and_order() {
        let rows = json!({"task-a":["outside-1","task-b","outside-2"],"task-b":[]});
        let result = partition(&rows).unwrap();
        assert_eq!(
            result["task-a"],
            json!({"internal":["task-b"],"external":["outside-1","outside-2"]})
        );
    }
    #[test]
    fn phase_gate_never_implicitly_accepts_deferred_dependencies() {
        let mut rows = vec![
            json!({"id":"core","depends_on":["late"]}),
            json!({"id":"late","depends_on":[],"verification_phase":"real_usage"}),
        ];
        assert_eq!(
            verification_schedule(&rows).unwrap_err(),
            "verification_deferred_blocks_development:core"
        );
        rows[0]["verification_phase"] = json!("secondary");
        assert!(verification_schedule(&rows).is_ok());
        rows[0]["verification_phase"] = Value::Null;
        assert_eq!(
            verification_schedule(&rows).unwrap_err(),
            "verification_phase_invalid"
        );
    }
}
