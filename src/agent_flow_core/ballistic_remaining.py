"""Recompute conditional remaining lanes without changing an active assignment."""
from __future__ import annotations

if __package__:
    from . import ballistic_capacity as cap
    from . import ballistic_trajectory as tr
else:
    import ballistic_capacity as cap
    import ballistic_trajectory as tr


def _pending(tasks, deps, projected):
    rows = projected["tasks"]
    remaining = {tid for tid, row in rows.items() if row["status"] != "verified"}
    return {tid: tr.Task(tr.Bounds(**rows[tid]["remaining_duration_ms"]),
                         tuple(sorted(deps[tid] & remaining)), tasks[tid].held)
            for tid in sorted(remaining)}


def _blockers(pending, projected, occupied):
    rows = projected["tasks"]
    reasons = {tid: "unresolved_occupancy_or_rework" for tid in pending
               if rows[tid]["status"] not in ("ready", "sleeping", "running")
               or (rows[tid]["status"] != "running" and rows[tid]["attempts"])}
    reasons.update({tid: "active_task_conflicts_with_frozen_plan" for tid in occupied
                    if _active_conflict(pending[tid], rows[tid])})
    return reasons


def _active_conflict(task, row):
    return bool(task.depends_on or task.held or not row["enabled"])


def _occupied(projected):
    return sorted(tid for tid, row in projected["tasks"].items()
                  if row["status"] == "running")


def _lane_state(tasks, workers, occupied):
    lanes = [[] for _ in range(workers)]
    available = [0] * workers
    finishes = {}
    for i, tid in enumerate(occupied):
        lanes[i].append(tid)
        finishes[tid] = available[i] = cap._reference_duration(tasks[tid])
    return available, lanes, finishes


def _reserved_lanes(tasks, deps, order, workers, occupied):
    available, lanes, finishes = _lane_state(tasks, workers, occupied)
    for tid in order:
        if tid not in finishes:
            cap._assign(tid, tasks, deps, available, finishes, lanes)
    return [lane for lane in lanes if lane]


def _select(tasks, workers, occupied):
    deps = tr._dependencies(tasks, ())
    order = tr._topological(deps)
    priority = cap._priority_order(deps, cap._tails(tasks, deps, order))
    return min(_candidates(tasks, deps, order, priority, workers, occupied), key=cap._rank)


def _candidates(tasks, deps, order, priority, workers, occupied):
    replay = cap._initial(tasks)
    for name, seq in (("remaining_topological", order), ("remaining_critical_tail", priority)):
        yield cap._candidate(tasks, replay, (),
                             _reserved_lanes(tasks, deps, seq, workers, occupied), name)


def _remaining_result(pending, projected, workers):
    occupied = _occupied(projected)
    blockers = _blockers(pending, projected, occupied)
    over_capacity = len(occupied) > workers
    count = cap._validate_workers(workers, pending)
    selected = None if blockers or over_capacity else _select(pending, count, occupied)
    return _report(pending, workers, occupied, blockers, over_capacity, selected)


def _report(pending, workers, occupied, blockers, over_capacity, selected):
    return {"status": "BLOCKED" if selected is None else "CONDITIONAL",
            "max_workers": workers, "occupied_tasks": occupied, "blockers": blockers,
            "observed_running_exceeds_capacity": over_capacity,
            "selected": selected, "remaining_task_count": len(pending)}


def remaining(tasks, replay, max_workers, *, serialization_edges=(), as_of_ms=None):
    """Running tasks reserve distinct lanes; uncertain occupancy blocks planning."""
    cap._validate_workers(max_workers, tasks)
    edges = tuple(serialization_edges)
    projection = tr.project(tasks, replay, as_of_ms=as_of_ms, serialization_edges=edges)
    return _from_projection(tasks, edges, projection, max_workers)


def _from_projection(tasks, edges, projection, max_workers):
    pending = _pending(tasks, tr._dependencies(tasks, edges), projection)
    return _seal(_remaining_result(pending, projection, max_workers), projection)


def _seal(result, projection):
    result.update(schema_version="ballistic-remaining-capacity.v1",
                  source_projection_sha256=projection["projection_sha256"],
                  not_execution_authority=True, conditional_not_guaranteed=True,
                  optimality_proven=False)
    result["schedule_sha256"] = tr.digest(result)
    return result
