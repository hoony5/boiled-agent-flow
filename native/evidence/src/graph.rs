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
type Graph = BTreeMap<String, Vec<String>>;
fn id(s: &str, label: &str) -> Result<()> {
    require(
        s.len() <= 64 && ID.is_match(s),
        &format!("invalid_identifier:{label}"),
    )
}
fn graph(tasks: &Value) -> Result<Graph> {
    let rows = tasks.as_object().ok_or("invalid_task_graph")?;
    let mut g = Graph::new();
    for (tid, task) in rows {
        id(tid, "task_id")?;
        let deps = task["depends_on"]
            .as_array()
            .ok_or_else(|| format!("invalid_task_dependencies:{tid}"))?;
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for dep in deps {
            let dep = dep.as_str().ok_or("invalid_identifier:dependency_id")?;
            id(dep, "dependency_id")?;
            require(seen.insert(dep), &format!("duplicate_dependency:{tid}"))?;
            out.push(dep.to_owned());
        }
        g.insert(tid.clone(), out);
    }
    for (tid, ds) in &g {
        require(
            ds.iter().all(|d| d != tid && g.contains_key(d)),
            &format!("unknown_or_self_dependency:{tid}"),
        )?;
    }
    Ok(g)
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Visiting,
    Done,
}
pub fn validate(tasks: &Value) -> Result<()> {
    let g = graph(tasks)?;
    let mut marks: BTreeMap<&str, Mark> = BTreeMap::new();
    for root in g.keys() {
        if marks.contains_key(root.as_str()) {
            continue;
        }
        let mut stack = vec![(root.as_str(), 0)];
        marks.insert(root, Mark::Visiting);
        while let Some((tid, offset)) = stack.last_mut() {
            let ds = &g[*tid];
            if *offset == ds.len() {
                marks.insert(*tid, Mark::Done);
                stack.pop();
                continue;
            }
            let dep = ds[*offset].as_str();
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
    Ok(())
}
