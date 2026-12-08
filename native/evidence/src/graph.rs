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
pub(crate) type Graph<'a> = BTreeMap<&'a str, Vec<&'a str>>;
fn id(s: &str, label: &str) -> Result<()> {
    if s.len() <= 64 && ID.is_match(s) {
        Ok(())
    } else {
        Err(format!("invalid_identifier:{label}"))
    }
}
fn graph(tasks: &Value) -> Result<Graph<'_>> {
    let rows = tasks.as_object().ok_or("invalid_task_graph")?;
    let mut g = Graph::new();
    for (tid, task) in rows {
        id(tid, "task_id")?;
        let deps = task["depends_on"]
            .as_array()
            .ok_or_else(|| format!("invalid_task_dependencies:{tid}"))?;
        let mut out = Vec::with_capacity(deps.len());
        let mut seen = BTreeSet::new();
        for dep in deps {
            let dep = dep.as_str().ok_or("invalid_identifier:dependency_id")?;
            id(dep, "dependency_id")?;
            if !seen.insert(dep) {
                return Err(format!("duplicate_dependency:{tid}"));
            }
            out.push(dep);
        }
        g.insert(tid.as_str(), out);
    }
    for (tid, ds) in &g {
        if !ds.iter().all(|d| d != tid && g.contains_key(d)) {
            return Err(format!("unknown_or_self_dependency:{tid}"));
        }
    }
    Ok(g)
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Visiting,
    Done,
}
pub fn validate(tasks: &Value) -> Result<()> {
    validated(tasks).map(|_| ())
}
pub(crate) fn validated(tasks: &Value) -> Result<Graph<'_>> {
    let g = graph(tasks)?;
    let mut marks: BTreeMap<&str, Mark> = BTreeMap::new();
    for &root in g.keys() {
        if marks.contains_key(root) {
            continue;
        }
        let mut stack = vec![(root, 0)];
        marks.insert(root, Mark::Visiting);
        while let Some((tid, offset)) = stack.last_mut() {
            let ds = &g[*tid];
            if *offset == ds.len() {
                marks.insert(*tid, Mark::Done);
                stack.pop();
                continue;
            }
            let dep = ds[*offset];
            *offset += 1;
            match marks.get(dep) {
                Some(Mark::Visiting) => return Err(format!("dependency_cycle:{dep}")),
                Some(Mark::Done) => {}
                None => {
                    marks.insert(dep, Mark::Visiting);
                    stack.push((dep, 0));
                }
            }
        }
    }
    Ok(g)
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
