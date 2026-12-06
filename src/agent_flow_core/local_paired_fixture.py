#!/usr/bin/env python3
"""Generate immutable synthetic Direct/Agent Flow paired QA fixture (no models).

Every report and output is an actual file. Deliberate false/true outcomes
exercise the frozen v2 pipeline, its hidden rubric and its scorecard.
Never interpret fixture observations as empirical agent performance.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from .contracts import FlowError, sha
from .local_paired_scorecard import ARMS, FROZEN_VERSION, compare
from .path_contract import is_link

CASES = ("alpha", "beta")
REPEATS = (1, 2)
OUTCOMES = {
    ("alpha", 1, "direct"): True,
    ("alpha", 1, "agent_flow"): True,
    ("alpha", 2, "direct"): False,
    ("alpha", 2, "agent_flow"): True,
    ("beta", 1, "direct"): True,
    ("beta", 1, "agent_flow"): False,
    ("beta", 2, "direct"): False,
    ("beta", 2, "agent_flow"): False,
}


def _file(root, name, value):
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    raw = value.encode("utf-8") if isinstance(value, str) else value
    with path.open("xb") as stream:
        stream.write(raw)
    return {"path": name, "sha256": sha(raw)}


def _json(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))


def _cases(root):
    return {case: {"input": _file(root, "inputs/" + case + ".txt",
                                   "SYNTHETIC_FIXTURE_ONLY:" + case),
                   "expected_tests": ["ac-answer"]} for case in CASES}


def _rubric(root):
    cases = {case: [{"id": "ac-answer", "path": "answer.txt",
                     "operator": "exact_text", "expected": "MATCH"}] for case in CASES}
    return _file(root, "rubric.json", _json({
        "version": "benchmark-declarative-qa.v1", "cases": cases}))


def _xml(passed, case, number, arm):
    tail = "" if passed else '<failure message="fixture mismatch"/>'
    return ('<testsuite name="' + case + '-' + str(number) + '-' + arm +
            '"><testcase name="ac-answer">' + tail + '</testcase></testsuite>')


def _usage(arm, number):
    return {"source": "operator_report",
            "duration_seconds": 2.0 * number + (1.0 if arm == "agent_flow" else 0.0),
            "model_calls": 0, "input_tokens": None,
            "output_tokens": None, "cost_usd": None}


def _trial(root, case, number, arm):
    passed = OUTCOMES[(case, number, arm)]
    workspace = "runs/" + case + "-" + str(number) + "-" + arm
    output = _file(root, workspace + "/answer.txt", "MATCH" if passed else "MISS")
    report = _file(root, "reports/" + case + "-" + str(number) + "-" + arm + ".xml",
                   _xml(passed, case, number, arm))
    return _trial_receipt(case, number, arm, workspace, output, report)


def _trial_receipt(case, number, arm, workspace, output, report):
    return {"case": case, "repeat": number, "arm": arm, "workspace": workspace,
            "output": {"path": "answer.txt", "sha256": output["sha256"]},
            "report": {**report, "format": "junit"}, "usage": _usage(arm, number)}


def _suite(root):
    return {"version": FROZEN_VERSION, "model_id": "synthetic-no-model",
            "provenance": "synthetic_fixture",
            "environment": _file(root, "environment.json",
                                 '{"runtime":"local-only","model":false}'),
            "rubric": _rubric(root), "cases": _cases(root),
            "repetitions": len(REPEATS), "trials": _trials(root)}


def _trials(root):
    return [_trial(root, case, number, arm) for case in CASES
            for number in REPEATS for arm in ARMS]


def create(out):
    root = Path(out)
    if root.exists() or is_link(root) or not root.parent.is_dir():
        raise FlowError("paired_fixture_requires_new_directory")
    if is_link(root.parent):
        raise FlowError("paired_fixture_parent_link")
    root.mkdir(mode=0o700, exist_ok=False)
    suite_file = root / "suite.json"
    _file(root, "suite.json", _json(_suite(root)))
    return suite_file


def _args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    return parser.parse_args(argv)


def main(argv=None):
    args = _args(argv)
    suite = create(args.out)
    result = compare(suite, sha(suite.read_bytes()))
    print(_json({"fixture": str(suite), "result": result}))
    return int(result["status"] != "complete_pairs")


if __name__ == "__main__":
    raise SystemExit(main())
