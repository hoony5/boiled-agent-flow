"""Actual CPU-work fixture: same outputs under one vs four execution lanes.

No LLM, network, subprocess, or application data. Timings are local, descriptive,
and not agent performance. Run from a checkout with the package installed.
"""
from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
import platform
from statistics import median
from time import perf_counter_ns

from agent_flow_core import ballistic_trajectory as tr
from agent_flow_core.ballistic_capacity import schedule
from agent_flow_core.ballistic_calibration import Sample, fit


ROOTS = ("a", "b", "c", "d")
PARENTS = {**{tid: () for tid in ROOTS}, "join": ROOTS}
ITERATIONS = 180_000
TRAIN = 3
HOLDOUT = 3


def _compute(tid, values):
    if tid == "join":
        return hashlib.sha256(b"".join(values[p] for p in ROOTS)).digest()
    return hashlib.pbkdf2_hmac("sha256", tid.encode(), b"ballistic-fixture", ITERATIONS)


def _oracle():
    roots = {tid: _compute(tid, {}) for tid in ROOTS}
    return {**roots, "join": _compute("join", roots)}


def _ms(start, end):
    return (end - start + 999_999) // 1_000_000


def _task(tid, predecessors, values):
    for future in predecessors:
        future.result()
    inputs = {p: values[p].result()[0] for p in PARENTS[tid]}
    start = perf_counter_ns()
    value = _compute(tid, inputs)
    return value, _ms(start, perf_counter_ns())


def _execute(pool, tasks, edges):
    futures = {}
    deps = tr._dependencies(tasks, edges)
    for tid in tr._topological(deps):
        pred = [futures[p] for p in sorted(deps[tid])]
        inputs = {p: futures[p] for p in PARENTS[tid]}
        futures[tid] = pool.submit(_task, tid, pred, inputs)
    return {tid: f.result() for tid, f in futures.items()}


def _run(tasks, candidate, expected, trial_id):
    edges = [tuple(e) for e in candidate["serialization_edges"]]
    start = perf_counter_ns()
    with ThreadPoolExecutor(max_workers=len(candidate["lanes"])) as pool:
        rows = _execute(pool, tasks, edges)
    elapsed = _ms(start, perf_counter_ns())
    if {tid: row[0] for tid, row in rows.items()} != expected:
        raise AssertionError("workload oracle mismatch")
    return _receipt(rows, elapsed, trial_id)


def _receipt(rows, elapsed, trial_id):
    return {"trial_id": trial_id, "wall_ms": elapsed,
            "task_ms": {tid: r[1] for tid, r in rows.items()},
            "output_sha256": {tid: hashlib.sha256(r[0]).hexdigest() for tid, r in rows.items()}}


def _tasks(durations):
    return {tid: tr.Task(tr.Bounds(durations[tid], durations[tid]), parents)
            for tid, parents in PARENTS.items()}


def _environment():
    return {"system": platform.system(), "machine": platform.machine(),
            "python": platform.python_version(), "logical_cpus": os.cpu_count(),
            "iterations_per_root": ITERATIONS, "roots": len(ROOTS)}


def _pilot(workers, expected):
    tasks = _tasks({tid: 1 for tid in PARENTS})
    candidate = schedule(tasks, workers)["selected"]
    return _run(tasks, candidate, expected, f"pilot-{workers}")


def _sample(row, cohort, bounds):
    return Sample(row["trial_id"], "mission", cohort, tr.digest(row), bounds, row["wall_ms"])


def _arm_result(workers, plan, rows, calibration, pilot):
    return {"workers": workers, "forecast": plan["selected"]["window_ms"],
            "lanes": plan["selected"]["lanes"], "pilot": pilot,
            "trials": rows, "median_wall_ms": median(r["wall_ms"] for r in rows),
            "calibration": calibration}


def _arm(workers, expected, environment):
    pilot = _pilot(workers, expected)
    tasks = _tasks(pilot["task_ms"])
    plan = schedule(tasks, workers)
    rows = [_run(tasks, plan["selected"], expected, f"{workers}-{i}")
            for i in range(TRAIN + HOLDOUT)]
    cohort = tr.digest({"environment": environment, "workers": workers,
                        "plan": plan["schedule_sha256"]})
    bounds = tr.Bounds(**plan["selected"]["window_ms"])
    samples = [_sample(row, cohort, bounds) for row in rows]
    calibration = fit(samples[:TRAIN], samples[TRAIN:], cohort=cohort)
    return _arm_result(workers, plan, rows, calibration, pilot)


def run():
    environment = _environment()
    expected = _oracle()
    single, scaled = [_arm(n, expected, environment) for n in (1, 4)]
    return {"kind": "measured_local_cpu_fixture_not_llm", "environment": environment,
            "single": single, "scaled": scaled, "output_oracle_passed": True,
            "model_calls": 0, "statistical_confidence": None}


if __name__ == "__main__":
    print(json.dumps(run(), indent=2, sort_keys=True))
