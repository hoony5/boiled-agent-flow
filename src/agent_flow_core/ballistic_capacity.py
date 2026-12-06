"""Deterministic, finite-worker planning on top of the Ballistic interval kernel.

A lane is a reserved sequential execution slot. Explicit serialization edges
must already include resource/conflict constraints. This is not a live scheduler.
"""
from __future__ import annotations

import heapq

if __package__:
    from . import ballistic_trajectory as tr
    from .ballistic_search import improve
else:
    import ballistic_trajectory as tr
    from ballistic_search import improve


def _reference_duration(task):
    if task.held:
        return 0
    return task.duration.upper if task.duration.upper is not None else task.duration.lower


def _tails(tasks, deps, order):
    followers = tr._followers(deps)
    tails = {}
    for tid in reversed(order):
        tails[tid] = _reference_duration(tasks[tid]) + max(
            (tails[c] for c in followers[tid]), default=0)
    return tails


def _priority_order(deps, tails):
    followers = tr._followers(deps)
    counts = {tid: len(ds) for tid, ds in deps.items()}
    ready = [(-tails[tid], tid) for tid, count in counts.items() if not count]
    heapq.heapify(ready)
    order = []
    while ready:
        order.append(_next(ready, followers, counts, tails))
    return order


def _next(ready, followers, counts, tails):
    _, tid = heapq.heappop(ready)
    for child in followers[tid]:
        counts[child] -= 1
        if not counts[child]:
            heapq.heappush(ready, (-tails[child], child))
    return tid


def _lane(available, earliest):
    # Earliest available lane, with deterministic tie breaking.
    index = min(range(len(available)), key=lambda i: (max(available[i], earliest), i))
    return index, max(available[index], earliest)


def _assign(tid, tasks, deps, available, finishes, lanes):
    earliest = max((finishes[p] for p in deps[tid]), default=0)
    lane, start = _lane(available, earliest)
    finish = start + _reference_duration(tasks[tid])
    lanes[lane].append(tid)
    finishes[tid] = available[lane] = finish


def _lanes(tasks, deps, order, workers):
    available = [0] * workers
    lanes = [[] for _ in available]
    finishes = {}
    for tid in order:
        _assign(tid, tasks, deps, available, finishes, lanes)
    return [lane for lane in lanes if lane]


def _lane_edges(lanes):
    return tuple((before, after) for lane in lanes for before, after in zip(lane, lane[1:]))


def _initial(tasks):
    replay = tr.Replay(tasks)
    replay.consume(1, 0, {tid: {"status": "ready", "attempts": 0, "enabled": True}
                          for tid in tasks})
    return replay


def _candidate(tasks, replay, fixed_edges, lanes, strategy):
    edges = tuple(sorted(set(fixed_edges) | set(_lane_edges(lanes))))
    result = tr.project(tasks, replay, serialization_edges=edges)
    return {"strategy": strategy, "lanes": lanes, "serialization_edges": [list(e) for e in edges],
            "window_ms": result["conditional_remaining_ms"],
            "tasks": {tid: row["window_ms"] for tid, row in result["tasks"].items()}}


def _rank(candidate):
    window = candidate["window_ms"]
    upper = window["upper"]
    return (upper is None, upper if upper is not None else window["lower"],
            window["lower"], len(candidate["lanes"]), candidate["strategy"])


def _validate_workers(max_workers, tasks):
    tr._check_tasks(tasks)
    if not tr._natural(max_workers) or max_workers == 0:
        raise ValueError("invalid_worker_capacity")
    return min(max_workers, max(1, len(tasks)))


def _candidates(tasks, edges, workers):
    deps = tr._dependencies(tasks, edges)
    order = tr._topological(deps)
    priority = _priority_order(deps, _tails(tasks, deps, order))
    replay = _initial(tasks)
    plans = _lane_plans(tasks, deps, order, priority, workers)
    for name, lanes in plans:
        yield _candidate(tasks, replay, edges, lanes, name)


def _lane_plans(tasks, deps, order, priority, workers):
    return (("topological", _lanes(tasks, deps, order, workers)),
            ("critical_tail", _lanes(tasks, deps, priority, workers)),
            ("serial_fallback", [order] if order else []))


def _summary(tasks, workers, candidates):
    best = min(candidates, key=_rank)
    return {"schema_version": "ballistic-capacity.v1", "max_workers": workers,
            "selected": best, "candidate_windows_ms": {
                x["strategy"]: x["window_ms"] for x in candidates},
            "unknown_or_held": sorted(tid for tid, t in tasks.items()
                                      if t.held or t.duration.upper is None)}


def schedule(tasks: dict[str, tr.Task], max_workers: int, *, serialization_edges=()):
    """Select among fixed-lane heuristics using conditional makespan; no dispatch."""
    workers = _validate_workers(max_workers, tasks)
    edges = tuple(serialization_edges)
    result = _summary(tasks, max_workers, list(_candidates(tasks, edges, workers)))
    return _sealed(tasks, edges, result)


def _sealed(tasks, edges, result):
    result["input_contract_sha256"] = tr._contract_digest(tasks, tr._dependencies(tasks, edges))
    result.update(optimality_proven=False, not_execution_authority=True,
                  conditional_not_guaranteed=True)
    result["schedule_sha256"] = tr.digest(result)
    return result


def compare(tasks, max_workers, *, serialization_edges=(), node_budget=None):
    edges = tuple(serialization_edges)
    options = {"serialization_edges": edges}
    planner = schedule if node_budget is None else optimize
    if node_budget is not None:
        options["node_budget"] = node_budget
    serial = planner(tasks, 1, **options)
    scaled = planner(tasks, max_workers, **options)
    return _comparison(serial, scaled)


def _comparison(serial, scaled):
    return {"serial": serial, "scaled": scaled,
            "same_task_contract": serial["input_contract_sha256"] == scaled["input_contract_sha256"],
            "scope": "conditional_fixed_lane_forecast_not_agent_performance"}


def optimize(tasks, max_workers, *, serialization_edges=(), node_budget=20_000):
    """Bounded exact upper-duration search, with a deterministic node budget."""
    if not tr._natural(node_budget) or node_budget > 50_000:
        raise ValueError("invalid_search_budget")
    edges = tuple(serialization_edges)
    result = schedule(tasks, max_workers, serialization_edges=edges)
    return _optimized(tasks, edges, result, node_budget)


def _optimized(tasks, edges, result, budget):
    upper = result["selected"]["window_ms"]["upper"]
    if upper is None:
        proof = {"termination": "UNKNOWN_DURATION", "optimality_proven": False,
                 "objective_lower_ms": None, "objective_upper_ms": None}
    else:
        proof = _search(tasks, edges, result, budget)
    return _with_proof(result, proof)


def _search(tasks, edges, result, budget):
    deps = tr._dependencies(tasks, edges)
    durations = {tid: task.duration.upper for tid, task in tasks.items()}
    workers = _validate_workers(result["max_workers"], tasks)
    upper = result["selected"]["window_ms"]["upper"]
    proof = improve(deps, durations, tr._topological(deps), workers, upper, budget)
    return _apply_search(tasks, edges, result, proof)


def _apply_search(tasks, edges, result, proof):
    lanes = proof.pop("lanes")
    if lanes is not None:
        candidate = _candidate(tasks, _initial(tasks), edges, lanes, "bounded_exact")
        if candidate["window_ms"]["upper"] != proof["objective_upper_ms"]:
            raise ValueError("search_projection_mismatch")
        result["selected"] = candidate
    return proof


def _with_proof(result, proof):
    result.pop("schedule_sha256")
    result["optimization"] = proof
    result["optimality_proven"] = proof["optimality_proven"]
    result["schedule_sha256"] = tr.digest(result)
    return result
