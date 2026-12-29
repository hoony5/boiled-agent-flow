//! Deterministic finite-worker capacity and conditional optimization.
use crate::{
    common::*,
    search::{self, Lanes},
    trajectory::{Rows, Status},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub fn reference(t: &Task) -> u64 {
    if t.held {
        0
    } else {
        t.duration.upper.unwrap_or(t.duration.lower)
    }
}
struct IndexedCapacity<'a> {
    graph: Topology<'a>,
    parent_offsets: Vec<usize>,
    parents: Vec<usize>,
    durations: Vec<u64>,
}
impl<'a> IndexedCapacity<'a> {
    fn new(tasks: &Tasks, deps: &'a Deps) -> Self {
        let graph = Topology::new(deps);
        let (parent_offsets, parents) = graph.parent_arrays();
        let durations = graph
            .names
            .iter()
            .map(|id| reference(&tasks[*id]))
            .collect();
        Self {
            graph,
            parent_offsets,
            parents,
            durations,
        }
    }
    fn tails(&self, order: &[usize]) -> Result<Vec<u64>> {
        let mut tails = vec![0; self.graph.names.len()];
        for &id in order.iter().rev() {
            let child = self
                .graph
                .successors(id)
                .iter()
                .map(|&c| tails[c])
                .max()
                .unwrap_or(0);
            tails[id] = add(self.durations[id], child)?;
        }
        Ok(tails)
    }
    fn lanes(&self, seq: &[usize], workers: usize, occupied: &[String]) -> Result<Lanes> {
        let mut available = Availability::new(workers);
        let mut lanes = vec![vec![]; workers];
        let mut finishes = vec![None; self.graph.names.len()];
        for (lane, name) in occupied.iter().enumerate() {
            let id = self.graph.names.binary_search(&name).unwrap();
            let finish = self.durations[id];
            finishes[id] = Some(finish);
            available.set(lane, finish);
            lanes[lane].push(name.clone());
        }
        for &id in seq {
            if finishes[id].is_some() {
                continue;
            }
            let earliest = self.parents[self.parent_offsets[id]..self.parent_offsets[id + 1]]
                .iter()
                .map(|&p| finishes[p].expect("topological dependency"))
                .max()
                .unwrap_or(0);
            let (lane, time) = available.select(earliest);
            let finish = add(earliest.max(time), self.durations[id])?;
            finishes[id] = Some(finish);
            available.set(lane, finish);
            lanes[lane].push(self.graph.names[id].clone());
        }
        Ok(lanes.into_iter().filter(|l| !l.is_empty()).collect())
    }
}

// Preserve the exact (max(earliest, available), lane index) ordering.
// For large lane counts, a minimum segment tree finds the first qualifying
// lane without scanning every lane. Small schedules retain the compact scan.
enum Availability {
    Small(Vec<u64>),
    Tree { leaves: usize, minimum: Vec<u64> },
}
impl Availability {
    fn new(workers: usize) -> Self {
        if workers < 64 {
            return Self::Small(vec![0; workers]);
        }
        let leaves = workers.next_power_of_two();
        let mut minimum = vec![u64::MAX; 2 * leaves];
        minimum[leaves..leaves + workers].fill(0);
        for i in (1..leaves).rev() {
            minimum[i] = minimum[2 * i].min(minimum[2 * i + 1]);
        }
        Self::Tree { leaves, minimum }
    }
    fn set(&mut self, lane: usize, finish: u64) {
        match self {
            Self::Small(a) => a[lane] = finish,
            Self::Tree { leaves, minimum } => {
                let mut i = *leaves + lane;
                minimum[i] = finish;
                while i > 1 {
                    i /= 2;
                    let value = minimum[2 * i].min(minimum[2 * i + 1]);
                    if minimum[i] == value {
                        break;
                    }
                    minimum[i] = value;
                }
            }
        }
    }
    fn select(&self, earliest: u64) -> (usize, u64) {
        match self {
            Self::Small(a) => a
                .iter()
                .copied()
                .enumerate()
                .min_by_key(|&(i, v)| (earliest.max(v), i))
                .unwrap(),
            Self::Tree { leaves, minimum } => {
                let threshold = earliest.max(minimum[1]);
                let mut i = 1;
                while i < *leaves {
                    i *= 2;
                    if minimum[i] > threshold {
                        i += 1;
                    }
                }
                (i - leaves, minimum[i])
            }
        }
    }
}
fn lane_edges(lanes: &Lanes, fixed: &Edges) -> Edges {
    let mut edges: BTreeSet<_> = fixed.iter().cloned().collect();
    for lane in lanes {
        for pair in lane.windows(2) {
            edges.insert((pair[0].clone(), pair[1].clone()));
        }
    }
    edges.into_iter().collect()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Candidate {
    strategy: String,
    lanes: Lanes,
    serialization_edges: Edges,
    window_ms: Bounds,
    tasks: Windows,
}
impl Candidate {
    fn rank(&self) -> (bool, u64, u64, usize, &str) {
        let b = self.window_ms;
        (
            b.upper.is_none(),
            b.upper.unwrap_or(b.lower),
            b.lower,
            self.lanes.len(),
            &self.strategy,
        )
    }
}
fn candidate(tasks: &Tasks, fixed: &Edges, lanes: Lanes, strategy: &str) -> Result<Candidate> {
    let edges = lane_edges(&lanes, fixed);
    let deps = dependencies(tasks, &edges)?;
    // Candidates are hypothetical initial schedules, not observed replay.
    // Computing their windows directly avoids allocating fake observations,
    // temporary parent vectors and per-task status/reason rows.
    let mut windows = Windows::new();
    for id in order(&deps, None)? {
        let task = &tasks[&id];
        let duration = if task.held {
            Bounds::unknown()
        } else {
            task.duration
        };
        let w = window(duration, deps[&id].iter().map(|p| windows[p]))?;
        windows.insert(id, w);
    }
    Ok(Candidate {
        strategy: strategy.into(),
        lanes,
        serialization_edges: edges,
        window_ms: mission(windows.values().copied()),
        tasks: windows,
    })
}
fn candidates(
    tasks: &Tasks,
    deps: &Deps,
    edges: &Edges,
    workers: usize,
    occupied: Option<&[String]>,
) -> Result<Vec<Candidate>> {
    let indexed = IndexedCapacity::new(tasks, deps);
    let seq = indexed.graph.order(|_| 0)?;
    let tails = indexed.tails(&seq)?;
    let critical = indexed.graph.order(|i| tails[i])?;
    let active = occupied.unwrap_or(&[]);
    let names = if occupied.is_some() {
        ("remaining_topological", "remaining_critical_tail")
    } else {
        ("topological", "critical_tail")
    };
    let mut out = vec![
        candidate(tasks, edges, indexed.lanes(&seq, workers, active)?, names.0)?,
        candidate(
            tasks,
            edges,
            indexed.lanes(&critical, workers, active)?,
            names.1,
        )?,
    ];
    if occupied.is_none() {
        out.push(candidate(
            tasks,
            edges,
            if seq.is_empty() {
                vec![]
            } else {
                vec![indexed.graph.materialize(&seq)]
            },
            "serial_fallback",
        )?);
    }
    Ok(out)
}
fn best(candidates: Vec<Candidate>) -> Candidate {
    candidates
        .into_iter()
        .min_by(|a, b| a.rank().cmp(&b.rank()))
        .unwrap()
}

fn proof(
    tasks: &Tasks,
    deps: &Deps,
    edges: &Edges,
    workers: usize,
    selected: &mut Candidate,
    budget: u64,
) -> Result<Value> {
    let Some(upper) = selected.window_ms.upper else {
        return Ok(
            json!({"termination":"UNKNOWN_DURATION","optimality_proven":false,
            "objective_lower_ms":null,"objective_upper_ms":null}),
        );
    };
    let durations = tasks
        .iter()
        .map(|(id, t)| (id.clone(), t.duration.upper.unwrap()))
        .collect();
    let result = search::improve(
        deps,
        &durations,
        &order(deps, None)?,
        workers,
        upper,
        budget,
    )?;
    if let Some(lanes) = result.lanes {
        let c = candidate(tasks, edges, lanes, "bounded_exact")?;
        require(
            c.window_ms.upper == Some(result.upper),
            "search_projection_mismatch",
        )?;
        *selected = c;
    }
    Ok(
        json!({"objective_lower_ms":result.lower,"objective_upper_ms":result.upper,
        "optimality_proven":result.proven,"visited_nodes":result.nodes,"search_attempted":result.attempted,
        "node_budget":result.budget,"termination":if result.proven {"PROVEN"} else if result.attempted {"BUDGET"} else {"HEURISTIC_ONLY"}}),
    )
}
pub fn schedule(
    tasks: &Tasks,
    max_workers: u64,
    edges: &Edges,
    budget: Option<u64>,
) -> Result<Value> {
    require(
        budget.is_none_or(|n| n <= search::MAX_NODES),
        "invalid_search_budget",
    )?;
    let workers = worker_count(max_workers, tasks)?;
    let deps = dependencies(tasks, edges)?;
    let candidates = candidates(tasks, &deps, edges, workers, None)?;
    let windows: BTreeMap<_, _> = candidates
        .iter()
        .map(|c| (c.strategy.clone(), c.window_ms))
        .collect();
    let mut selected = best(candidates);
    let opt = budget
        .map(|n| proof(tasks, &deps, edges, workers, &mut selected, n))
        .transpose()?;
    let mut result = json!({"schema_version":"ballistic-capacity.v1","max_workers":max_workers,
        "selected":selected,"candidate_windows_ms":windows,
        "unknown_or_held":tasks.iter().filter(|(_,t)|t.held||t.duration.upper.is_none()).map(|(id,_)|id).collect::<Vec<_>>(),
        "input_contract_sha256":contract_digest(tasks,&deps),
        "optimality_proven":opt.as_ref().is_some_and(|p|p["optimality_proven"]==true),
        "not_execution_authority":true,"conditional_not_guaranteed":true});
    if let Some(value) = opt {
        result["optimization"] = value;
    }
    seal(&mut result, "schedule_sha256");
    Ok(result)
}
pub fn compare(tasks: &Tasks, workers: u64, edges: &Edges, budget: Option<u64>) -> Result<Value> {
    let serial = schedule(tasks, 1, edges, budget)?;
    let scaled = schedule(tasks, workers, edges, budget)?;
    Ok(
        json!({"same_task_contract":serial["input_contract_sha256"]==scaled["input_contract_sha256"],
        "serial":serial,"scaled":scaled,"scope":"conditional_fixed_lane_forecast_not_agent_performance"}),
    )
}
fn pending(tasks: &Tasks, deps: &Deps, rows: &Rows) -> Result<Tasks> {
    let active: BTreeSet<_> = rows
        .iter()
        .filter(|(_, r)| r.status != Status::Verified)
        .map(|(id, _)| id.clone())
        .collect();
    active
        .iter()
        .map(|id| {
            let duration = rows[id].remaining_duration_ms;
            duration.validate()?;
            Ok((
                id.clone(),
                Task {
                    duration,
                    depends_on: deps[id].intersection(&active).cloned().collect(),
                    held: tasks[id].held,
                },
            ))
        })
        .collect()
}
fn blockers(tasks: &Tasks, rows: &Rows, occupied: &[String]) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for id in tasks.keys() {
        let row = &rows[id];
        if !matches!(
            row.status,
            Status::Ready | Status::Sleeping | Status::Running
        ) || (row.status != Status::Running && row.attempts != 0)
        {
            result.insert(id.clone(), "unresolved_occupancy_or_rework".into());
        }
    }
    for id in occupied {
        if !tasks[id].depends_on.is_empty() || tasks[id].held || !rows[id].enabled {
            result.insert(id.clone(), "active_task_conflicts_with_frozen_plan".into());
        }
    }
    result
}
pub fn from_projection(
    tasks: &Tasks,
    edges: &Edges,
    projected: &Value,
    max_workers: u64,
) -> Result<Value> {
    worker_count(max_workers, tasks)?;
    let deps = dependencies(tasks, edges)?;
    order(&deps, None)?;
    let mut check = projected.clone();
    let expected = check
        .as_object_mut()
        .ok_or("invalid_projection")?
        .remove("projection_sha256");
    require(
        expected == Some(json!(digest(&check))),
        "projection_digest_mismatch",
    )?;
    require(
        projected["contract_sha256"] == contract_digest(tasks, &deps),
        "projection_contract_mismatch",
    )?;
    let rows: Rows = decode(projected["tasks"].clone())?;
    require(
        rows.keys().eq(tasks.keys()),
        "trajectory_observation_task_mismatch",
    )?;
    let pending = pending(tasks, &deps, &rows)?;
    let occupied: Vec<_> = rows
        .iter()
        .filter(|(_, r)| r.status == Status::Running)
        .map(|(id, _)| id.clone())
        .collect();
    let blockers = blockers(&pending, &rows, &occupied);
    let over_capacity = occupied.len() as u64 > max_workers;
    let count = worker_count(max_workers, &pending)?;
    let selected = if blockers.is_empty() && !over_capacity {
        let deps = dependencies(&pending, &vec![])?;
        Some(best(candidates(
            &pending,
            &deps,
            &vec![],
            count,
            Some(&occupied),
        )?))
    } else {
        None
    };
    let mut result = json!({"status":if selected.is_none() {"BLOCKED"} else {"CONDITIONAL"},
        "max_workers":max_workers,"occupied_tasks":occupied,"blockers":blockers,
        "observed_running_exceeds_capacity":over_capacity,"selected":selected,"remaining_task_count":pending.len(),
        "schema_version":"ballistic-remaining-capacity.v1","source_projection_sha256":projected["projection_sha256"],
        "not_execution_authority":true,"conditional_not_guaranteed":true,"optimality_proven":false});
    seal(&mut result, "schedule_sha256");
    Ok(result)
}

#[cfg(test)]
mod propagation_tests {
    use super::*;
    use proptest::prelude::*;

    fn legacy_tails(tasks: &Tasks, deps: &Deps, seq: &[String]) -> Result<BTreeMap<String, u64>> {
        let f = followers(deps);
        let mut out = BTreeMap::new();
        for id in seq.iter().rev() {
            let child = f[id].iter().map(|c| out[c]).max().unwrap_or(0);
            out.insert(id.clone(), add(reference(&tasks[id]), child)?);
        }
        Ok(out)
    }
    fn legacy_lanes(
        tasks: &Tasks,
        deps: &Deps,
        seq: &[String],
        workers: usize,
        occupied: &[String],
    ) -> Result<Lanes> {
        let mut available = vec![0; workers];
        let mut lanes = vec![vec![]; workers];
        let mut finishes = BTreeMap::<String, u64>::new();
        for (lane, id) in occupied.iter().enumerate() {
            let finish = reference(&tasks[id]);
            available[lane] = finish;
            lanes[lane].push(id.clone());
            finishes.insert(id.clone(), finish);
        }
        for id in seq {
            if finishes.contains_key(id) {
                continue;
            }
            let earliest = deps[id].iter().map(|p| finishes[p]).max().unwrap_or(0);
            let (lane, time) = available
                .iter()
                .copied()
                .enumerate()
                .min_by_key(|&(i, v)| (earliest.max(v), i))
                .unwrap();
            let finish = add(earliest.max(time), reference(&tasks[id]))?;
            available[lane] = finish;
            lanes[lane].push(id.clone());
            finishes.insert(id.clone(), finish);
        }
        Ok(lanes.into_iter().filter(|l| !l.is_empty()).collect())
    }
    proptest! {
        #[test]
        fn reverse_propagation_and_borrowed_lanes_match_legacy(
            durations in prop::collection::vec((0u64..100,any::<bool>(),any::<bool>()),1..100),
            links in prop::collection::vec((0usize..100,0usize..100),0..1000),
            workers in 1usize..100,
        ){
            let n=durations.len();
            let names:Vec<_>=(0..n).map(|i|format!("task-{:04}",n-i)).collect();
            let mut deps:Deps=names.iter().cloned().map(|id|(id,BTreeSet::new())).collect();
            for (a,b) in links {
                let (a,b)=(a%n,b%n);
                if a<b {deps.get_mut(&names[b]).unwrap().insert(names[a].clone());}
            }
            let tasks:Tasks=names.iter().cloned().zip(durations.into_iter().map(|(lo,known,held)|Task{
                duration:Bounds{lower:lo,upper:known.then_some(lo)},depends_on:vec![],held})).collect();
            let seq=order(&deps,None).unwrap();
            let indexed=IndexedCapacity::new(&tasks,&deps);
            let order_ids=indexed.graph.order(|_|0).unwrap();
            let tails=indexed.tails(&order_ids).unwrap();
            let legacy=legacy_tails(&tasks,&deps,&seq).unwrap();
            prop_assert_eq!(indexed.graph.materialize(&order_ids),seq.clone());
            for (i,name) in indexed.graph.names.iter().enumerate() {
                prop_assert_eq!(tails[i],legacy[*name]);
            }
            let critical=indexed.graph.order(|i|tails[i]).unwrap();
            let old_critical=order(&deps,Some(&legacy)).unwrap();
            prop_assert_eq!(indexed.graph.materialize(&critical),old_critical.clone());
            let occupied:Vec<_>=seq.iter().filter(|id|deps[*id].is_empty()).take(workers.min(3)).cloned().collect();
            for active in [&[][..],occupied.as_slice()] {
                prop_assert_eq!(indexed.lanes(&order_ids,workers,active),legacy_lanes(&tasks,&deps,&seq,workers,active));
                prop_assert_eq!(indexed.lanes(&critical,workers,active),legacy_lanes(&tasks,&deps,&old_critical,workers,active));
            }
        }
    }
}

#[cfg(test)]
mod availability_tests {
    use super::Availability;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn lane_index_matches_independent_scan(
            count in 1usize..257,
            operations in prop::collection::vec((any::<usize>(), any::<u64>(), any::<u64>()), 1..256)
        ) {
            let mut expected = vec![0; count];
            let mut actual = Availability::new(count);
            for (index, finish, earliest) in operations {
                let lane = index % count;
                expected[lane] = finish;
                actual.set(lane, finish);
                for at in [0, earliest, u64::MAX] {
                    let oracle = expected.iter().copied().enumerate()
                        .min_by_key(|&(i, v)| (at.max(v), i)).unwrap();
                    prop_assert_eq!(actual.select(at), oracle);
                }
            }
        }
    }

    #[test]
    fn padding_and_equal_maximum_availability_are_not_extra_lanes() {
        let mut lanes = Availability::new(65);
        for i in 0..65 {
            lanes.set(i, u64::MAX);
        }
        assert_eq!(lanes.select(0), (0, u64::MAX));
        lanes.set(64, 1);
        assert_eq!(lanes.select(0), (64, 1));
        assert_eq!(lanes.select(u64::MAX), (0, u64::MAX));
    }
}
