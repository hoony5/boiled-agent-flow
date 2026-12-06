"""Bounded exact search of the finite, fixed-duration worker-lane objective.

The objective is conditional makespan at declared upper durations. Every
acyclic feasible lane order admits a topological construction; DFS enumerates
ready tasks and lane choices. Prune only prefixes that cannot improve the
incumbent. This proves nothing about real-world completion or agent quality.
"""
from __future__ import annotations

MAX_TASKS = 9
MAX_NODES = 50_000


class Search:
    def __init__(self, deps, durations, workers, best, lower, budget):
        self.deps, self.durations = deps, durations
        self.best, self.lower, self.budget = best, lower, budget
        self.nodes = 0
        self.best_lanes = None
        self.lanes = [[] for _ in range(workers)]
        self.available = [0] * workers
        self.finishes = {}
        self.exhausted = True

    def _stop(self):
        if self.best == self.lower:
            return True
        if self.nodes >= self.budget:
            self.exhausted = False
            return True
        return False

    def visit(self):
        if self._stop():
            return
        self.nodes += 1
        if len(self.finishes) == len(self.deps):
            self.best = max(self.available, default=0)
            self.best_lanes = [lane[:] for lane in self.lanes if lane]
            return
        for tid in sorted(self.deps):
            if tid not in self.finishes and self.deps[tid] <= self.finishes.keys():
                self._choices(tid)
                if self._stop():
                    return

    def _choices(self, tid):
        earliest = max((self.finishes[p] for p in self.deps[tid]), default=0)
        seen = set()
        for i, available in enumerate(self.available):
            if available in seen:
                continue
            seen.add(available)
            end = max(earliest, available) + self.durations[tid]
            if end < self.best:
                self._place(tid, i, end)
            if self._stop():
                return

    def _place(self, tid, lane, end):
        previous = self.available[lane]
        self.lanes[lane].append(tid)
        self.finishes[tid] = self.available[lane] = end
        self.visit()
        del self.finishes[tid]
        self.lanes[lane].pop()
        self.available[lane] = previous


def lower_bound(durations, deps, order, workers):
    finish = {}
    for tid in order:
        finish[tid] = durations[tid] + max((finish[p] for p in deps[tid]), default=0)
    work = (sum(durations.values()) + workers - 1) // workers
    return max(work, max(finish.values(), default=0))


def improve(deps, durations, order, workers, incumbent, budget):
    lower = lower_bound(durations, deps, order, workers)
    search = Search(deps, durations, workers, incumbent, lower, budget)
    attempted = len(deps) <= MAX_TASKS and budget > 0 and incumbent > lower
    if attempted:
        search.visit()
    proven = search.best == lower or (attempted and search.exhausted)
    return _result(search, lower, attempted, proven)


def _result(search, lower, attempted, proven):
    return {"lanes": search.best_lanes, "objective_lower_ms": search.best if proven else lower,
            "objective_upper_ms": search.best, "optimality_proven": proven,
            "visited_nodes": search.nodes, "search_attempted": attempted,
            "node_budget": search.budget,
            "termination": "PROVEN" if proven else ("BUDGET" if attempted else "HEURISTIC_ONLY")}
