"""Ballistic trajectory: deterministic projections of host-verified observations.

No clock, model, worker, or I/O. Integer millisecond windows are conditional,
not execution authority. The host owns journal integrity and acceptance.
"""
from __future__ import annotations

from dataclasses import dataclass
import hashlib
import heapq
import json


VERSION = "ballistic-trajectory.v1"
STATES = frozenset(("sleeping", "ready", "running", "paused", "blocked", "submitted", "verified"))
IDLE = frozenset(("sleeping", "ready"))


def _natural(value):
    return type(value) is int and value >= 0


def _require(condition, reason):
    if not condition:
        raise ValueError(reason)


def digest(value):
    raw = json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False)
    return hashlib.sha256(raw.encode("utf-8")).hexdigest()


def _digest_valid(value):
    return value is None or (isinstance(value, str) and len(value) == 64
                             and all(c in "0123456789abcdef" for c in value))


@dataclass(frozen=True, slots=True)
class Bounds:
    lower: int
    upper: int | None

    def __post_init__(self):
        _require(_natural(self.lower) and
                 (self.upper is None or _natural(self.upper) and self.upper >= self.lower),
                 "invalid_duration_bounds")

    def json(self):
        return {"lower": self.lower, "upper": self.upper}


@dataclass(frozen=True, slots=True)
class Task:
    duration: Bounds
    depends_on: tuple[str, ...] = ()
    held: bool = False

    def __post_init__(self):
        _require(isinstance(self.duration, Bounds) and type(self.held) is bool and
                 isinstance(self.depends_on, tuple) and
                 all(isinstance(x, str) and x for x in self.depends_on) and
                 len(set(self.depends_on)) == len(self.depends_on), "invalid_task_contract")


@dataclass(frozen=True, slots=True)
class Observation:
    status: str = "sleeping"
    attempts: int = 0
    enabled: bool = False
    started_ms: int | None = None
    finished_ms: int | None = None
    interrupted: bool = False


def _status_fields(update):
    _require(isinstance(update, dict) and isinstance(update.get("status"), str) and
             update["status"] in STATES and _natural(update.get("attempts")) and
             type(update.get("enabled")) is bool, "invalid_task_observation")
    return update["status"], update["attempts"], update["enabled"]


def _observation_times(old, status, attempts, at_ms):
    start = old.started_ms
    if old.attempts == 0 and attempts == 1 and status == "running":
        start = at_ms
    finish = None
    if status == "verified":
        finish = old.finished_ms if old.status == "verified" else at_ms
    return start, finish


def _interrupted(old, status, attempts):
    return (old.interrupted or attempts > 1 or attempts < old.attempts or
            status in ("paused", "blocked") or
            (old.status == "running" and status in IDLE) or
            (old.status == "verified" and status != "verified"))


def observe(old: Observation, update: dict, at_ms: int | None) -> Observation:
    """Reduce host-observed status; reopening invalidates timing comparability."""
    status, attempts, enabled = _status_fields(update)
    start, finish = _observation_times(old, status, attempts, at_ms)
    return Observation(status, attempts, enabled, start, finish,
                       _interrupted(old, status, attempts))


class Replay:
    """Replay a contiguous, host-verified event prefix, without storing a second log."""

    def __init__(self, task_ids):
        self.tasks = {tid: Observation() for tid in task_ids}
        self.seq = 0
        self.at_ms = None
        self.clock_reliable = True
        self.source_digest = None

    def _check(self, seq, at_ms, updates, source_digest):
        _require(type(seq) is int and seq == self.seq + 1, "observation_sequence_gap_or_replay")
        _require(at_ms is None or _natural(at_ms), "invalid_observation_time")
        _require(isinstance(updates, dict) and set(updates) <= self.tasks.keys(),
                 "unknown_observation_task")
        _require(_digest_valid(source_digest), "invalid_observation_digest")

    def consume(self, seq, at_ms, updates, source_digest=None):
        self._check(seq, at_ms, updates, source_digest)
        changes = {tid: observe(self.tasks[tid], row, at_ms) for tid, row in updates.items()}
        self.clock_reliable &= (at_ms is not None and
                                (self.at_ms is None or at_ms >= self.at_ms))
        self.tasks.update(changes)
        self.seq, self.at_ms, self.source_digest = seq, at_ms, source_digest

    def snapshot(self):
        return dict(self.tasks)


def _max_upper(values):
    return None if None in values else max(values, default=0)


def _window(start, duration):
    lo, hi = start
    end = None if hi is None or duration["upper"] is None else hi + duration["upper"]
    return {"earliest_start": lo, "latest_start": hi,
            "earliest_finish": lo + duration["lower"], "latest_finish": end}


def conditional_window(duration, predecessor_windows):
    """Shared interval arithmetic, including legacy minute-valued windows."""
    parents = tuple(predecessor_windows)
    lo = max((x["earliest_finish"] for x in parents), default=0)
    hi = _max_upper([x["latest_finish"] for x in parents])
    return _window((lo, hi), duration)


def _check_tasks(tasks):
    _require(isinstance(tasks, dict) and all(isinstance(k, str) and k and
             isinstance(v, Task) for k, v in tasks.items()), "invalid_task_graph")


def _dependencies(tasks, edges):
    _check_tasks(tasks)
    deps = {tid: set(task.depends_on) for tid, task in tasks.items()}
    for before, after in edges:
        _require(before in tasks and after in tasks, "unknown_serialization_task")
        deps[after].add(before)
    _require(all(tid not in ds and ds <= tasks.keys() for tid, ds in deps.items()),
             "unknown_or_self_dependency")
    return deps


def _followers(deps):
    followers = {tid: [] for tid in deps}
    for tid, ds in deps.items():
        for parent in ds:
            followers[parent].append(tid)
    return followers


def _pop_ready(ready, followers, counts):
    tid = heapq.heappop(ready)
    for child in followers[tid]:
        counts[child] -= 1
        if counts[child] == 0:
            heapq.heappush(ready, child)
    return tid


def _topological(deps):
    followers = _followers(deps)
    counts = {tid: len(ds) for tid, ds in deps.items()}
    ready = [tid for tid, n in counts.items() if n == 0]
    heapq.heapify(ready)
    order = []
    while ready:
        order.append(_pop_ready(ready, followers, counts))
    _require(len(order) == len(deps), "trajectory_constraint_cycle")
    return order


def _unknown(reason):
    return Bounds(0, None), reason


def _elapsed_bounds(duration, elapsed):
    upper = duration.upper
    if upper is not None and elapsed >= upper:
        return _unknown("declared_upper_exceeded_or_reached")
    return Bounds(max(0, duration.lower - elapsed),
                  None if upper is None else upper - elapsed), "running_conditional"


def _running(task, obs, now_ms):
    if obs.interrupted or obs.attempts != 1 or obs.started_ms is None or now_ms is None:
        return _unknown("running_duration_unresolved")
    elapsed = now_ms - obs.started_ms
    if elapsed < 0:
        return _unknown("clock_unreliable")
    return _elapsed_bounds(task.duration, elapsed)


def _remaining(task, obs, now_ms):
    if obs.status == "verified":
        return Bounds(0, 0), "host_verified"
    if task.held:
        return _unknown("plan_hold")
    if obs.status == "running":
        return _running(task, obs, now_ms)
    if obs.status not in IDLE or obs.attempts:
        return _unknown("awaiting_rework_review_or_recovery")
    return task.duration, ("pending_conditional" if obs.enabled else "activation_assumed_immediate")


def _adjusted_remaining(task, obs, parents, now_ms):
    if obs.status == "running" and any(p["status"] != "verified" for p in parents):
        return _unknown("running_with_unverified_predecessor")
    return _remaining(task, obs, now_ms)


def _task_window(task, obs, parents, now_ms):
    remaining, reason = _adjusted_remaining(task, obs, parents, now_ms)
    windows = [] if obs.status == "verified" else [p["window_ms"] for p in parents]
    return {"status": obs.status, "attempts": obs.attempts, "enabled": obs.enabled,
            "reason": reason, "remaining_duration_ms": remaining.json(),
            "window_ms": conditional_window(remaining.json(), windows)}


def _duration_sample(task, obs, clock_ok):
    if (obs.status != "verified" or not clock_ok or obs.interrupted or obs.attempts != 1 or
            obs.started_ms is None or obs.finished_ms is None or task.duration.upper is None):
        return None
    elapsed = obs.finished_ms - obs.started_ms
    return _sample(task.duration, elapsed) if elapsed >= 0 else None


def _sample(duration, elapsed):
    outside = max(0, duration.lower - elapsed, elapsed - duration.upper)
    return {"observed_wall_ms": elapsed, "declared_ms": duration.json(),
            "covered": outside == 0, "outside_ms": outside}


def _mission_window(rows):
    windows = [row["window_ms"] for row in rows.values()]
    return {"lower": max((w["earliest_finish"] for w in windows), default=0),
            "upper": _max_upper([w["latest_finish"] for w in windows])}


def _clock(replay, as_of_ms):
    _require(as_of_ms is None or _natural(as_of_ms), "invalid_as_of")
    now_ms = replay.at_ms if as_of_ms is None else as_of_ms
    reliable = replay.clock_reliable and now_ms is not None and (
        replay.at_ms is None or now_ms >= replay.at_ms)
    return now_ms, reliable


def _rows(tasks, replay, deps, now_ms):
    rows = {}
    for tid in _topological(deps):
        rows[tid] = _task_window(tasks[tid], replay.tasks[tid],
                                 [rows[p] for p in sorted(deps[tid])], now_ms)
    return rows


def _samples(tasks, replay, clock_ok):
    return {tid: sample for tid, task in tasks.items()
            if (sample := _duration_sample(task, replay.tasks[tid], clock_ok)) is not None}


def _contract_digest(tasks, deps):
    return digest({tid: {"duration_ms": task.duration.json(), "held": task.held,
                         "predecessors": sorted(deps[tid])} for tid, task in tasks.items()})


def _prepare(tasks, replay, as_of_ms, edges):
    _check_tasks(tasks)
    _require(set(tasks) == replay.tasks.keys(), "trajectory_observation_task_mismatch")
    now_ms, clock_ok = _clock(replay, as_of_ms)
    deps = _dependencies(tasks, edges)
    rows = _rows(tasks, replay, deps, now_ms if clock_ok else None)
    return rows, _samples(tasks, replay, clock_ok), now_ms, clock_ok, deps


def project(tasks: dict[str, Task], replay: Replay, *, as_of_ms=None, serialization_edges=()):
    """Immediate-dispatch conditional windows; no capacity or unknown retry model."""
    rows, samples, now_ms, clock_ok, deps = _prepare(tasks, replay, as_of_ms, serialization_edges)
    result = _projection(replay, rows, samples, now_ms, clock_ok)
    result["contract_sha256"] = _contract_digest(tasks, deps)
    result["projection_sha256"] = digest(result)
    return result


def _calibration(samples, complete):
    return {"samples": samples, "count": len(samples),
            "covered": sum(s["covered"] for s in samples.values()),
            "total_outside_ms": sum(s["outside_ms"] for s in samples.values()),
            "completed_not_comparable": complete - len(samples), "statistical_confidence": None}


def _summary(rows, samples):
    complete = sum(row["status"] == "verified" for row in rows.values())
    return {"host_verified_tasks": complete, "total_tasks": len(rows),
            "all_tasks_host_verified": bool(rows) and complete == len(rows),
            "conditional_remaining_ms": _mission_window(rows),
            "calibration": _calibration(samples, complete)}


def _projection(replay, rows, samples, now_ms, clock_ok):
    return {"schema_version": VERSION, "source_seq": replay.seq, "source_digest": replay.source_digest,
            "as_of_ms": now_ms, "clock_reliable": clock_ok, "tasks": rows,
            **_summary(rows, samples), "not_execution_authority": True,
            "independent_product_qa": False, "conditional_not_guaranteed": True}
