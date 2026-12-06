"""Frozen paired v2 contract: input/output SHA, hidden QA and operator reports.

Read-only; never executes models or tests. Neither an operator report nor the
local declarative grader independently authenticates real product quality.
"""
from __future__ import annotations

from pathlib import Path

from .contracts import FlowError, sha
from .local_declarative_qa import _bounded_file, _ids
from .local_declarative_qa import evaluate as grade
from .local_paired_scorecard import (
    ARMS,
    FROZEN_VERSION,
    _repeat_key,
    _safe_file,
    _summary,
    _usage,
)
from .local_test_report_qa import evaluate as report_grade
from .path_contract import is_link, safe_relative

FIELDS = {"version", "model_id", "provenance", "environment",
          "rubric", "cases", "repetitions", "trials"}
TRIAL = {"case", "repeat", "arm", "workspace", "output", "report", "usage"}
HEX = set("0123456789abcdef")


def compare_frozen(root, suite, pinned):
    _contract(suite)
    cases = _cases(root, suite["cases"])
    rubric = _evidence(root, suite["rubric"], 2_000_000)
    environment = _evidence(root, suite["environment"], 2_000_000)
    rows = _trials(root, suite, cases)
    result = _summary(_simple(suite, cases), rows, pinned)
    return {**result, **_provenance(suite, rubric, environment, cases, rows)}


def _contract(suite):
    if not isinstance(suite, dict) or set(suite) != FIELDS:
        raise FlowError("paired_frozen_fields_invalid")
    if suite["version"] != FROZEN_VERSION:
        raise FlowError("paired_frozen_version_invalid")
    _identity(suite)
    _dimensions(suite)


def _identity(suite):
    if (not isinstance(suite["model_id"], str) or
            not 1 <= len(suite["model_id"]) <= 120):
        raise FlowError("paired_frozen_model_id_invalid")
    if suite["provenance"] not in {"operator_supplied", "synthetic_fixture"}:
        raise FlowError("paired_frozen_provenance_invalid")


def _dimensions(suite):
    cases, repeats, trials = suite["cases"], suite["repetitions"], suite["trials"]
    if not isinstance(cases, dict) or not 1 <= len(cases) <= 40:
        raise FlowError("paired_cases_invalid")
    if type(repeats) is not int or not 1 <= repeats <= 10:
        raise FlowError("paired_repeat_invalid")
    if not isinstance(trials, list) or len(trials) > 800:
        raise FlowError("paired_trial_count_invalid")


def _cases(root, cases):
    result = {}
    for case_id, record in cases.items():
        _case_id(case_id, record)
        result[case_id] = {"tests": record["expected_tests"],
                           "input_sha256": _evidence(root, record["input"], 2_000_000)}
    return result


def _case_id(case_id, record):
    if not isinstance(case_id, str) or not 1 <= len(case_id) <= 100:
        raise FlowError("paired_case_id_invalid")
    if not isinstance(record, dict) or set(record) != {"input", "expected_tests"}:
        raise FlowError("paired_frozen_case_invalid")
    _ids(record["expected_tests"])


def _evidence(root, record, limit):
    if not isinstance(record, dict) or set(record) != {"path", "sha256"}:
        raise FlowError("paired_frozen_evidence_invalid")
    digest = _digest(record["sha256"])
    raw = _bounded_file(_safe_file(root, record["path"]), limit)
    if sha(raw) != digest:
        raise FlowError("paired_frozen_evidence_sha_drift")
    return digest


def _digest(value):
    if not isinstance(value, str) or len(value) != 64 or set(value) - HEX:
        raise FlowError("paired_frozen_sha256_required")
    return value


def _simple(suite, cases):
    return {"cases": {case: row["tests"] for case, row in cases.items()},
            "repetitions": suite["repetitions"]}


def _trials(root, suite, cases):
    rows, workspaces, reports = {}, set(), set()
    simple = _simple(suite, cases)
    for row in suite["trials"]:
        key, workspace, report = _trial_key(root, row, simple)
        _unique(key, workspace, report, rows, workspaces, reports)
        rows[key] = _trial(root, suite, cases[key[0]], row, workspace)
        workspaces.add(workspace)
        reports.add(report)
    return rows


def _unique(key, workspace, report, rows, workspaces, reports):
    if key in rows or workspace in workspaces or report in reports:
        raise FlowError("paired_frozen_duplicate_trial_or_evidence")


def _trial_key(root, row, suite):
    if not isinstance(row, dict) or set(row) != TRIAL:
        raise FlowError("paired_frozen_trial_fields_invalid")
    if row["case"] not in suite["cases"] or row["arm"] not in ARMS:
        raise FlowError("paired_frozen_trial_identity_invalid")
    key = _repeat_key(row["case"], row["repeat"], row["arm"], suite)
    workspace = _workspace(root, row["workspace"])
    return key, workspace, _report_path(root, row["report"])


def _report_path(root, report):
    if not isinstance(report, dict) or set(report) != {"path", "sha256", "format"}:
        raise FlowError("paired_frozen_report_invalid")
    return _safe_file(root, report["path"]).resolve()


def _workspace(root, relative):
    name = safe_relative(relative)
    folder = root / name
    if not folder.resolve().is_relative_to(root.resolve()):
        raise FlowError("paired_frozen_workspace_outside_suite")
    parents = (root / Path(*name.parts[:i]) for i in range(1, len(name.parts) + 1))
    if is_link(root) or any(is_link(part) for part in parents) or not folder.is_dir():
        raise FlowError("paired_frozen_workspace_unsafe")
    return folder.resolve()


def _trial(root, suite, case, row, workspace):
    output = _evidence(workspace, row["output"], 1_000_000)
    reported = _report(root, row, case["tests"])
    local = grade(workspace, _safe_file(root, suite["rubric"]["path"]),
                  suite["rubric"]["sha256"], row["case"], case["tests"])
    return _trial_result(row, case, output, reported, local)


def _report(root, row, tests):
    info = row["report"]
    path = _safe_file(root, info["path"])
    return report_grade(path, info["sha256"], row["case"], tests, info["format"])


def _trial_result(row, case, output, reported, local):
    report_passed = reported["failed"] == 0
    rubric_passed = local["failed"] == 0
    return {**_trial_evidence(row, case, output, local),
            "passed": report_passed and rubric_passed,
            "reported_passed": report_passed, "declarative_passed": rubric_passed}


def _trial_evidence(row, case, output, local):
    return {"qa_sha256": row["report"]["sha256"],
            "input_sha256": case["input_sha256"], "output_sha256": output,
            "rubric_sha256": local["rubric_sha256"],
            "declarative_receipt_sha256": sha(local["xml"]),
            "usage": _usage(row["usage"]), "independent_product_qa": False}


def _provenance(suite, rubric, environment, cases, rows):
    disagreements = [_mismatch(key) for key, row in sorted(rows.items())
                     if row["reported_passed"] != row["declarative_passed"]]
    return {**_source_details(suite, rubric, environment, cases),
            "local_qa_disagreements": disagreements,
            "local_qa_concordant": not disagreements}


def _source_details(suite, rubric, environment, cases):
    return {"suite_version": FROZEN_VERSION, "model_id": suite["model_id"],
            "provenance": suite["provenance"], "rubric_sha256": rubric,
            "environment_sha256": environment,
            "case_input_sha256": {case: row["input_sha256"] for case, row in cases.items()},
            "independent_product_qa": False, "model_and_env_equal_operator_asserted": True}


def _mismatch(key):
    return {"case": key[0], "repeat": key[1], "arm": key[2]}
