"""Interleaved actual local CPU trials, disjoint rank-calibration holdout.

Reuse the original workload and oracle. No LLM or network. These are local
wall times, not proof of exchangeability or of agent equivalence.
"""
from __future__ import annotations

import json
from statistics import median
from agent_flow_core.ballistic_calibration import fit_ranked
from agent_flow_core.ballistic_capacity import optimize
from agent_flow_core.ballistic_trajectory import Bounds, digest
from ballistic_workload import _environment, _oracle, _pilot, _tasks, _run, _sample

TRAIN = 12
HOLDOUT = 8
WORKERS = (1, 4)


def _arm(workers, expected):
    pilot = _pilot(workers, expected)
    tasks = _tasks(pilot["task_ms"])
    plan = optimize(tasks, workers)
    return {"workers": workers, "pilot": pilot, "tasks": tasks, "plan": plan, "trials": []}


def _trial(arm, expected, i):
    row = _run(arm["tasks"], arm["plan"]["selected"], expected, f'{arm["workers"]}-{i}')
    arm["trials"].append(row)


def _report(arm, environment):
    plan, rows = arm["plan"], arm["trials"]
    bounds = Bounds(**plan["selected"]["window_ms"])
    cohort = digest({"environment": environment, "schedule": plan["schedule_sha256"]})
    samples = [_sample(row, cohort, bounds) for row in rows]
    calibration = fit_ranked(samples[:TRAIN], samples[TRAIN:], cohort=cohort)
    return _arm_result(arm, calibration)


def _arm_result(arm, calibration):
    plan, rows = arm["plan"], arm["trials"]
    return {"workers": arm["workers"], "pilot": arm["pilot"], "plan": plan,
            "trials": rows, "median_wall_ms": median(r["wall_ms"] for r in rows),
            "calibration": calibration}


def run():
    expected, environment = _oracle(), _environment()
    arms = {n: _arm(n, expected) for n in WORKERS}
    _interleaved(arms, expected)
    return _result(arms, environment)


def _interleaved(arms, expected):
    for i in range(TRAIN + HOLDOUT):
        for n in WORKERS if i % 2 == 0 else reversed(WORKERS):
            _trial(arms[n], expected, i)


def _result(arms, environment):
    reports = [_report(arms[n], environment) for n in WORKERS]
    return {"kind": "interleaved_local_cpu_not_llm", "environment": environment,
            "training_per_arm": TRAIN, "holdout_per_arm": HOLDOUT, "arms": reports,
            "output_oracle_passed": True, "model_calls": 0}


if __name__ == "__main__":
    print(json.dumps(run(), indent=2, sort_keys=True))
