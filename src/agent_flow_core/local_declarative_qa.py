"""SHA-pinned offline QA from hidden rubric; no code execution or model calls.

The operator owns a rubric *outside* the worker's workspace. Only bounded
file existence and UTF-8 comparisons are performed. This is not signed or
independent product certification.
"""
from __future__ import annotations

import json
import re
import xml.etree.ElementTree as ET
from pathlib import Path

from .contracts import FlowError, sha, validate_id
from .path_contract import is_link, safe_relative

VERSION = "benchmark-declarative-qa.v1"
OPERATORS = frozenset({"exists", "contains", "exact_text"})
SHA = re.compile(r"[0-9a-f]{64}\Z")


def evaluate(workspace, rubric_file, rubric_sha, case_id, required):
    root = _workspace(Path(workspace))
    _hidden(root, Path(rubric_file))
    rules = _rubric(Path(rubric_file), rubric_sha, case_id, required)
    entries = [_one(root, rule) for rule in rules]
    return _result(entries, rubric_sha, case_id)


def _workspace(root):
    if is_link(root) or not root.is_dir():
        raise FlowError("qa_workspace_invalid")
    return root.resolve()


def _hidden(root, path):
    if path.resolve().is_relative_to(root):
        raise FlowError("qa_hidden_rubric_inside_worker_workspace")


def _rubric(path, pinned, case_id, expected):
    validate_id(case_id, "qa_case")
    _ids(expected)
    if not isinstance(pinned, str) or not SHA.fullmatch(pinned):
        raise FlowError("qa_rubric_sha256_required")
    raw = _bounded_file(path, 2_000_000)
    if sha(raw) != pinned:
        raise FlowError("qa_rubric_source_hash_drift")
    return _parse(raw, case_id, expected)


def _parse(raw, case_id, expected):
    try:
        data = json.loads(raw)
    except (UnicodeError, ValueError) as exc:
        raise FlowError("qa_requires_declarative_rubric") from exc
    if not isinstance(data, dict) or set(data) != {"version", "cases"}:
        raise FlowError("qa_rubric_contract_invalid")
    if data["version"] != VERSION or not isinstance(data["cases"], dict):
        raise FlowError("qa_rubric_version_invalid")
    return _rules(data["cases"].get(case_id), expected)


def _ids(expected):
    if not isinstance(expected, list) or not 1 <= len(expected) <= 128:
        raise FlowError("qa_expected_test_ids_required")
    if any(not isinstance(x, str) or not x or len(x) > 120 for x in expected):
        raise FlowError("qa_expected_test_id_invalid")
    if len(set(expected)) != len(expected):
        raise FlowError("qa_duplicate_expected_test_id")


def _rules(rules, expected):
    if not isinstance(rules, list) or len(rules) != len(expected):
        raise FlowError("qa_rule_count_mismatch")
    for rule in rules:
        _rule(rule)
    if len({rule["id"] for rule in rules}) != len(rules):
        raise FlowError("qa_duplicate_rule_id")
    if {rule["id"] for rule in rules} != set(expected):
        raise FlowError("qa_expected_test_identity_mismatch")
    return rules


def _rule(value):
    if not isinstance(value, dict) or set(value) != {"id", "path", "operator", "expected"}:
        raise FlowError("qa_rule_fields_invalid")
    safe_relative(value["path"])
    if value["operator"] not in OPERATORS:
        raise FlowError("qa_operator_not_allowed")
    _expected(value)


def _expected(value):
    expected = value["expected"]
    if not isinstance(expected, str) or len(expected) > 4000:
        raise FlowError("qa_expected_text_invalid")
    if value["operator"] == "contains" and not expected:
        raise FlowError("qa_empty_contains_not_allowed")


def _bounded_file(path, maximum):
    if is_link(path) or not path.is_file():
        raise FlowError("qa_unsafe_local_file")
    stats = path.stat()
    if not 1 <= stats.st_size <= maximum or stats.st_nlink > 1:
        raise FlowError("qa_local_file_size_or_hardlink")
    return path.read_bytes()


def _one(root, rule):
    raw = _output(root, rule["path"])
    passed = _match(raw, rule)
    return {"id": rule["id"], "passed": passed,
            "actual_sha256": sha(raw) if raw is not None else None,
            "source_path": rule["path"], "operator": rule["operator"]}


def _output(root, relative):
    name = safe_relative(relative)
    path = root / name
    if not path.resolve().is_relative_to(root):
        raise FlowError("qa_outside_workspace")
    parents = (root / Path(*name.parts[:i]) for i in range(1, len(name.parts) + 1))
    if any(is_link(part) for part in parents):
        raise FlowError("qa_linked_workspace_file_forbidden")
    if not path.exists():
        return None
    return _bounded_file(path, 1_000_000)


def _match(raw, rule):
    if raw is None:
        return False
    if rule["operator"] == "exists":
        return True
    try:
        actual = raw.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise FlowError("qa_expected_utf8_text") from exc
    if rule["operator"] == "contains":
        return rule["expected"] in actual
    return actual == rule["expected"]


def _result(entries, rubric_sha, case_id):
    passed = sum(item["passed"] for item in entries)
    return {"case_id": case_id, "rubric_sha256": rubric_sha,
            "checks": entries, "passed": passed,
            "failed": len(entries) - passed, "xml": _xml(case_id, entries),
            "independent_product_qa": False, "source": "local_declarative_qa"}


def _xml(case_id, entries):
    root = ET.Element("testsuite", {"name": "local-declarative-qa",
                                     "case": case_id, "tests": str(len(entries))})
    for item in entries:
        child = ET.SubElement(root, "testcase", {"name": item["id"]})
        if not item["passed"]:
            ET.SubElement(child, "failure", {"message": "declared_assertion_not_met"})
    return ET.tostring(root, encoding="utf-8", xml_declaration=True)
