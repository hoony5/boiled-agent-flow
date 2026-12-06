//! Bounded exact search of the declared-upper-duration objective.
use crate::common::*;
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_TASKS: usize = 9;
pub const MAX_NODES: u64 = 50_000;
pub type Lanes = Vec<Vec<String>>;
pub struct SearchResult {
    pub lanes: Option<Lanes>,
    pub lower: u64,
    pub upper: u64,
    pub proven: bool,
    pub nodes: u64,
    pub attempted: bool,
    pub budget: u64,
}
struct Search<'a> {
    deps: &'a Deps,
    durations: &'a BTreeMap<String, u64>,
    best: u64,
    lower: u64,
    budget: u64,
    nodes: u64,
    exhausted: bool,
    best_lanes: Option<Lanes>,
    lanes: Lanes,
    available: Vec<u64>,
    finishes: BTreeMap<String, u64>,
}
impl Search<'_> {
    fn stop(&mut self) -> bool {
        if self.best == self.lower {
            return true;
        }
        if self.nodes >= self.budget {
            self.exhausted = false;
            return true;
        }
        false
    }
    fn visit(&mut self) -> Result<()> {
        if self.stop() {
            return Ok(());
        }
        self.nodes += 1;
        if self.finishes.len() == self.deps.len() {
            self.best = self.available.iter().copied().max().unwrap_or(0);
            self.best_lanes = Some(
                self.lanes
                    .iter()
                    .filter(|l| !l.is_empty())
                    .cloned()
                    .collect(),
            );
            return Ok(());
        }
        let ready: Vec<_> = self
            .deps
            .iter()
            .filter(|(tid, ds)| {
                !self.finishes.contains_key(*tid)
                    && ds.iter().all(|d| self.finishes.contains_key(d))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ready {
            self.choices(&id)?;
            if self.stop() {
                break;
            }
        }
        Ok(())
    }
    fn choices(&mut self, id: &str) -> Result<()> {
        let earliest = self.deps[id]
            .iter()
            .map(|p| self.finishes[p])
            .max()
            .unwrap_or(0);
        let mut seen = BTreeSet::new();
        for lane in 0..self.available.len() {
            let previous = self.available[lane];
            if !seen.insert(previous) {
                continue;
            }
            let end = add(earliest.max(previous), self.durations[id])?;
            if end < self.best {
                self.place(id, lane, end)?;
            }
            if self.stop() {
                break;
            }
        }
        Ok(())
    }
    fn place(&mut self, id: &str, lane: usize, end: u64) -> Result<()> {
        let previous = self.available[lane];
        self.lanes[lane].push(id.to_owned());
        self.available[lane] = end;
        self.finishes.insert(id.to_owned(), end);
        let result = self.visit();
        self.finishes.remove(id);
        self.lanes[lane].pop();
        self.available[lane] = previous;
        result
    }
}
pub fn lower_bound(
    durations: &BTreeMap<String, u64>,
    deps: &Deps,
    order: &[String],
    workers: usize,
) -> Result<u64> {
    let mut finish = BTreeMap::new();
    for id in order {
        let parent = deps[id].iter().map(|p| finish[p]).max().unwrap_or(0);
        finish.insert(id.clone(), add(parent, durations[id])?);
    }
    let work = sum(durations.values().copied())?.div_ceil(workers as u64);
    Ok(work.max(finish.values().copied().max().unwrap_or(0)))
}
pub fn improve(
    deps: &Deps,
    durations: &BTreeMap<String, u64>,
    order: &[String],
    workers: usize,
    best: u64,
    budget: u64,
) -> Result<SearchResult> {
    let lower = lower_bound(durations, deps, order, workers)?;
    let mut s = Search {
        deps,
        durations,
        best,
        lower,
        budget,
        nodes: 0,
        exhausted: true,
        best_lanes: None,
        lanes: vec![vec![]; workers],
        available: vec![0; workers],
        finishes: BTreeMap::new(),
    };
    let attempted = deps.len() <= MAX_TASKS && budget > 0 && best > lower;
    if attempted {
        s.visit()?;
    }
    let proven = s.best == lower || (attempted && s.exhausted);
    Ok(SearchResult {
        lanes: s.best_lanes,
        lower: if proven { s.best } else { lower },
        upper: s.best,
        proven,
        nodes: s.nodes,
        attempted,
        budget,
    })
}
