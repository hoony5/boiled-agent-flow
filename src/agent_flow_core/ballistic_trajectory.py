"""Compatibility types and transport for the Rust Ballistic kernel.

All graph, observation, interval and projection calculations are native.
The existing host owns the journal and acceptance, not this API.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass
import hashlib
import json

if __package__:
    from .ballistic_native import call
else:
    from ballistic_native import call

VERSION = "ballistic-trajectory.v1"
STATES = frozenset(("sleeping", "ready", "running", "paused", "blocked", "submitted", "verified"))
IDLE = frozenset(("sleeping", "ready"))


def _natural(value):
    return type(value) is int and 0 <= value <= (1 << 64) - 1


def _require(condition, reason):
    if not condition:
        raise ValueError(reason)


def _digest_valid(value):
    return value is None or (isinstance(value, str) and len(value) == 64
                             and all(c in "0123456789abcdef" for c in value))


def digest(value):
    """Preserve the Python host's canonical serialization contract."""
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(",", ":"),
                                     allow_nan=False).encode("utf-8")).hexdigest()


@dataclass(frozen=True, slots=True)
class Bounds:
    lower: int
    upper: int | None

    def __post_init__(self):
        _require(_natural(self.lower) and
                 (self.upper is None or _natural(self.upper) and self.upper >= self.lower),
                 "invalid_duration_bounds")

    def json(self):
        return asdict(self)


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


def _meta(replay):
    return {k: getattr(replay, k) for k in ("seq", "at_ms", "clock_reliable", "source_digest")}


def _snapshot(replay):
    return {**_meta(replay), "tasks": {k: asdict(v) for k, v in replay.tasks.items()}}


def _check_tasks(tasks):
    _require(isinstance(tasks, dict) and all(isinstance(k, str) and k and
             isinstance(v, Task) for k, v in tasks.items()), "invalid_task_graph")


def _task_json(tasks):
    _check_tasks(tasks)
    return {k: asdict(v) for k, v in tasks.items()}


class Replay:
    """Host-owned compact state; each changed observation is reduced in Rust."""

    def __init__(self, task_ids):
        self.tasks = {tid: Observation() for tid in task_ids}
        self.seq = 0
        self.at_ms = None
        self.clock_reliable = True
        self.source_digest = None

    def consume(self, seq, at_ms, updates, source_digest=None):
        _require(isinstance(updates, dict) and set(updates) <= self.tasks.keys(),
                 "unknown_observation_task")
        result = self._native_update(seq, at_ms, updates, source_digest)
        self.tasks.update({k: Observation(**v) for k, v in result["updates"].items()})
        for k, v in result["meta"].items():
            setattr(self, k, v)

    def _native_update(self, seq, at_ms, updates, source_digest):
        return call("observe", meta=_meta(self),
                    current={k: asdict(self.tasks[k]) for k in updates},
                    event={"seq": seq, "at_ms": at_ms, "updates": updates,
                           "source_digest": source_digest})

    def snapshot(self):
        return dict(self.tasks)


def observe(old, update, at_ms):
    replay = Replay(("task",))
    replay.tasks["task"] = old
    replay.consume(1, at_ms, {"task": update})
    return replay.tasks["task"]


def project(tasks, replay, *, as_of_ms=None, serialization_edges=()):
    return call("project", tasks=_task_json(tasks), replay=_snapshot(replay),
                as_of_ms=as_of_ms, serialization_edges=list(serialization_edges))


def conditional_window(duration, predecessor_windows):
    return call("window", duration=duration, parents=list(predecessor_windows))


def _dependencies(tasks, edges):
    rows = call("graph", tasks=_task_json(tasks), serialization_edges=list(edges))
    return {k: set(v) for k, v in rows.items()}


def _topological(deps):
    return call("order", dependencies={k: sorted(v) for k, v in deps.items()})
