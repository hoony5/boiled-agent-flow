//! Bounded exact search of the declared-upper-duration objective.
use crate::common::*;
use std::collections::BTreeMap;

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
// At most nine validated tasks enter exact search. Compact task indices,
// bit masks and fixed arrays preserve the previous lexical DFS order while
// avoiding per-node string maps, ready vectors and lane-equivalence sets.
struct Search<'a> {
    names: Vec<&'a String>,
    parents: [u16; MAX_TASKS],
    durations: [u64; MAX_TASKS],
    best: u64,
    lower: u64,
    budget: u64,
    nodes: u64,
    exhausted: bool,
    best_lanes: Option<Lanes>,
    lanes: [[usize; MAX_TASKS]; MAX_TASKS],
    lengths: [usize; MAX_TASKS],
    available: [u64; MAX_TASKS],
    finishes: [u64; MAX_TASKS],
    workers: usize,
    all: u16,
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
    fn visit(&mut self, placed: u16) -> Result<()> {
        if self.stop() {
            return Ok(());
        }
        self.nodes += 1;
        if placed == self.all {
            self.best = self.available[..self.workers]
                .iter()
                .copied()
                .max()
                .unwrap_or(0);
            self.best_lanes = Some(
                (0..self.workers)
                    .filter(|&lane| self.lengths[lane] != 0)
                    .map(|lane| {
                        self.lanes[lane][..self.lengths[lane]]
                            .iter()
                            .map(|&id| self.names[id].clone())
                            .collect()
                    })
                    .collect(),
            );
            return Ok(());
        }
        for id in 0..self.names.len() {
            let bit = 1u16 << id;
            if placed & bit != 0 || self.parents[id] & !placed != 0 {
                continue;
            }
            self.choices(id, placed | bit)?;
            if self.stop() {
                break;
            }
        }
        Ok(())
    }
    fn choices(&mut self, id: usize, placed: u16) -> Result<()> {
        let mut pending = self.parents[id];
        let mut earliest = 0;
        while pending != 0 {
            let parent = pending.trailing_zeros() as usize;
            pending &= pending - 1;
            earliest = earliest.max(self.finishes[parent]);
        }
        for lane in 0..self.workers {
            let previous = self.available[lane];
            if self.available[..lane].contains(&previous) {
                continue;
            }
            let end = add(earliest.max(previous), self.durations[id])?;
            if end < self.best {
                self.place(id, lane, end, placed)?;
            }
            if self.stop() {
                break;
            }
        }
        Ok(())
    }
    fn place(&mut self, id: usize, lane: usize, end: u64, placed: u16) -> Result<()> {
        let previous = self.available[lane];
        self.lanes[lane][self.lengths[lane]] = id;
        self.lengths[lane] += 1;
        self.available[lane] = end;
        self.finishes[id] = end;
        let result = self.visit(placed);
        self.lengths[lane] -= 1;
        self.available[lane] = previous;
        // Stale finish slots are never read: a dependency is eligible only
        // while its bit is set in the branch's placed mask.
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
    let attempted = deps.len() <= MAX_TASKS && budget > 0 && best > lower;
    if !attempted {
        let proven = best == lower;
        return Ok(SearchResult {
            lanes: None,
            lower: if proven { best } else { lower },
            upper: best,
            proven,
            nodes: 0,
            attempted,
            budget,
        });
    }
    let names: Vec<_> = deps.keys().collect();
    let mut parents = [0u16; MAX_TASKS];
    let mut indexed_durations = [0u64; MAX_TASKS];
    for (i, name) in names.iter().enumerate() {
        indexed_durations[i] = durations[*name];
        for parent in &deps[*name] {
            parents[i] |= 1u16 << names.binary_search(&parent).unwrap();
        }
    }
    let all = (1u16 << names.len()) - 1;
    let mut s = Search {
        names,
        parents,
        durations: indexed_durations,
        best,
        lower,
        budget,
        nodes: 0,
        exhausted: true,
        best_lanes: None,
        lanes: [[0; MAX_TASKS]; MAX_TASKS],
        lengths: [0; MAX_TASKS],
        available: [0; MAX_TASKS],
        finishes: [0; MAX_TASKS],
        workers,
        all,
    };
    s.visit(0)?;
    let proven = s.best == lower || s.exhausted;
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

#[cfg(test)]
mod tests;
