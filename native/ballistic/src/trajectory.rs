//! Replay and conditional remaining trajectory.
use crate::common::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Sleeping,
    Ready,
    Running,
    Paused,
    Blocked,
    Submitted,
    Verified,
}
impl Status {
    fn idle(self) -> bool {
        matches!(self, Self::Sleeping | Self::Ready)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub status: Status,
    pub attempts: u64,
    pub enabled: bool,
    pub started_ms: Option<u64>,
    pub finished_ms: Option<u64>,
    pub interrupted: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Update {
    pub status: Status,
    pub attempts: u64,
    pub enabled: bool,
}
pub type Observations = BTreeMap<String, Observation>;
pub type Updates = BTreeMap<String, Update>;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    pub tasks: Observations,
    pub seq: u64,
    pub at_ms: Option<u64>,
    pub clock_reliable: bool,
    pub source_digest: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub seq: u64,
    pub at_ms: Option<u64>,
    pub updates: Updates,
    #[serde(default)]
    pub source_digest: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReplayMeta {
    pub seq: u64,
    pub at_ms: Option<u64>,
    pub clock_reliable: bool,
    pub source_digest: Option<String>,
}
pub fn observe(old: &Observation, up: &Update, at: Option<u64>) -> Observation {
    let start = if old.attempts == 0 && up.attempts == 1 && up.status == Status::Running {
        at
    } else {
        old.started_ms
    };
    let finish = if up.status != Status::Verified {
        None
    } else if old.status == Status::Verified {
        old.finished_ms
    } else {
        at
    };
    let interrupted = old.interrupted
        || up.attempts > 1
        || up.attempts < old.attempts
        || matches!(up.status, Status::Paused | Status::Blocked)
        || (old.status == Status::Running && up.status.idle())
        || (old.status == Status::Verified && up.status != Status::Verified);
    Observation {
        status: up.status,
        attempts: up.attempts,
        enabled: up.enabled,
        started_ms: start,
        finished_ms: finish,
        interrupted,
    }
}
pub fn apply(
    meta: ReplayMeta,
    current: &Observations,
    e: &Event,
) -> Result<(ReplayMeta, Observations)> {
    require(
        meta.seq.checked_add(1) == Some(e.seq),
        "observation_sequence_gap_or_replay",
    )?;
    require(
        e.source_digest.as_deref().is_none_or(valid_digest),
        "invalid_observation_digest",
    )?;
    require(
        e.updates.keys().all(|id| current.contains_key(id)),
        "unknown_observation_task",
    )?;
    let updates = e
        .updates
        .iter()
        .map(|(id, u)| (id.clone(), observe(&current[id], u, e.at_ms)))
        .collect();
    let clock = meta.clock_reliable
        && e.at_ms.is_some()
        && meta
            .at_ms
            .is_none_or(|old| e.at_ms.is_some_and(|at| at >= old));
    Ok((
        ReplayMeta {
            seq: e.seq,
            at_ms: e.at_ms,
            clock_reliable: clock,
            source_digest: e.source_digest.clone(),
        },
        updates,
    ))
}
impl Replay {
    pub fn empty(tasks: &Tasks) -> Self {
        Self {
            tasks: tasks
                .keys()
                .map(|id| (id.clone(), Observation::default()))
                .collect(),
            seq: 0,
            at_ms: None,
            clock_reliable: true,
            source_digest: None,
        }
    }
    pub fn initial(tasks: &Tasks) -> Self {
        Self {
            tasks: tasks
                .keys()
                .map(|id| {
                    (
                        id.clone(),
                        Observation {
                            status: Status::Ready,
                            enabled: true,
                            ..Default::default()
                        },
                    )
                })
                .collect(),
            seq: 1,
            at_ms: Some(0),
            clock_reliable: true,
            source_digest: None,
        }
    }
    pub fn meta(&self) -> ReplayMeta {
        ReplayMeta {
            seq: self.seq,
            at_ms: self.at_ms,
            clock_reliable: self.clock_reliable,
            source_digest: self.source_digest.clone(),
        }
    }
    pub fn consume(&mut self, event: &Event) -> Result<()> {
        let (meta, updates) = apply(self.meta(), &self.tasks, event)?;
        self.tasks.extend(updates);
        self.seq = meta.seq;
        self.at_ms = meta.at_ms;
        self.clock_reliable = meta.clock_reliable;
        self.source_digest = meta.source_digest;
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Row {
    pub status: Status,
    pub attempts: u64,
    pub enabled: bool,
    pub reason: String,
    pub remaining_duration_ms: Bounds,
    pub window_ms: Window,
}
pub type Rows = BTreeMap<String, Row>;
fn unknown(reason: &'static str) -> (Bounds, &'static str) {
    (Bounds::unknown(), reason)
}
fn running(task: &Task, o: &Observation, now: Option<u64>) -> (Bounds, &'static str) {
    if o.interrupted || o.attempts != 1 || o.started_ms.is_none() || now.is_none() {
        return unknown("running_duration_unresolved");
    }
    let Some(elapsed) = now.unwrap().checked_sub(o.started_ms.unwrap()) else {
        return unknown("clock_unreliable");
    };
    if task.duration.upper.is_some_and(|hi| elapsed >= hi) {
        return unknown("declared_upper_exceeded_or_reached");
    }
    (
        Bounds {
            lower: task.duration.lower.saturating_sub(elapsed),
            upper: task.duration.upper.map(|hi| hi - elapsed),
        },
        "running_conditional",
    )
}
fn remaining(
    task: &Task,
    o: &Observation,
    parents: &[&Row],
    now: Option<u64>,
) -> (Bounds, &'static str) {
    if o.status == Status::Running && parents.iter().any(|p| p.status != Status::Verified) {
        return unknown("running_with_unverified_predecessor");
    }
    if o.status == Status::Verified {
        return (Bounds::zero(), "host_verified");
    }
    if task.held {
        return unknown("plan_hold");
    }
    if o.status == Status::Running {
        return running(task, o, now);
    }
    if !o.status.idle() || o.attempts != 0 {
        return unknown("awaiting_rework_review_or_recovery");
    }
    (
        task.duration,
        if o.enabled {
            "pending_conditional"
        } else {
            "activation_assumed_immediate"
        },
    )
}
pub fn rows(tasks: &Tasks, replay: &Replay, deps: &Deps, now: Option<u64>) -> Result<Rows> {
    let mut out = Rows::new();
    for id in order(deps, None)? {
        let o = &replay.tasks[&id];
        let parents: Vec<_> = deps[&id].iter().map(|d| &out[d]).collect();
        let (b, reason) = remaining(&tasks[&id], o, &parents, now);
        let w = window(
            b,
            parents
                .iter()
                .filter(|_| o.status != Status::Verified)
                .map(|p| p.window_ms),
        )?;
        out.insert(
            id,
            Row {
                status: o.status,
                attempts: o.attempts,
                enabled: o.enabled,
                reason: reason.into(),
                remaining_duration_ms: b,
                window_ms: w,
            },
        );
    }
    Ok(out)
}
fn samples(tasks: &Tasks, replay: &Replay, clock: bool) -> BTreeMap<String, Value> {
    if !clock {
        return BTreeMap::new();
    }
    tasks
        .iter()
        .filter_map(|(id, task)| {
            let o = &replay.tasks[id];
            if o.status != Status::Verified || o.interrupted || o.attempts != 1 {
                return None;
            }
            let elapsed = o.finished_ms?.checked_sub(o.started_ms?)?;
            let outside = task
                .duration
                .lower
                .saturating_sub(elapsed)
                .max(elapsed.saturating_sub(task.duration.upper?));
            Some((
                id.clone(),
                json!({"observed_wall_ms": elapsed, "declared_ms":task.duration,
            "covered": outside == 0, "outside_ms": outside}),
            ))
        })
        .collect()
}
pub fn project(tasks: &Tasks, replay: &Replay, edges: &Edges, as_of: Option<u64>) -> Result<Value> {
    require(
        tasks.keys().eq(replay.tasks.keys()),
        "trajectory_observation_task_mismatch",
    )?;
    require(
        replay.source_digest.as_deref().is_none_or(valid_digest),
        "invalid_observation_digest",
    )?;
    let now = as_of.or(replay.at_ms);
    let clock = replay.clock_reliable
        && now.is_some()
        && replay.at_ms.is_none_or(|at| now.is_some_and(|n| n >= at));
    let deps = dependencies(tasks, edges)?;
    let rows = rows(tasks, replay, &deps, if clock { now } else { None })?;
    let samples = samples(tasks, replay, clock);
    let complete = rows
        .values()
        .filter(|r| r.status == Status::Verified)
        .count();
    let covered = samples.values().filter(|s| s["covered"] == true).count();
    let outside = sum(samples.values().map(|s| s["outside_ms"].as_u64().unwrap()))?;
    let mut result = json!({"schema_version":"ballistic-trajectory.v1",
        "source_seq": replay.seq, "source_digest":replay.source_digest,
        "as_of_ms": now, "clock_reliable": clock, "tasks": rows,
        "host_verified_tasks":complete,"total_tasks":rows.len(),
        "all_tasks_host_verified":!rows.is_empty() && complete==rows.len(),
        "conditional_remaining_ms":mission(rows.values().map(|r|r.window_ms)),
        "calibration":{"samples":samples,"count":samples.len(),"covered":covered,
          "total_outside_ms":outside,"completed_not_comparable":complete-samples.len(),
          "statistical_confidence":null},
        "not_execution_authority":true,"independent_product_qa":false,
        "conditional_not_guaranteed":true,"contract_sha256":contract_digest(tasks,&deps)});
    seal(&mut result, "projection_sha256");
    Ok(result)
}
