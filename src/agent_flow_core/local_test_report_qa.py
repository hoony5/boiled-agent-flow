"""Read SHA-pinned JUnit/TRX evidence from an operator-run functional test.

Only parses bytes. It does not run arbitrary workspace code or claim the
report was independently authenticated. A forged operator report remains
possible; consumer Verify-stage policy owns final receipt/authorization.
"""
from __future__ import annotations

import re
from pathlib import Path

from .contracts import FlowError, sha
from .report_parser import localname, parse_report_tree
from .local_declarative_qa import _bounded_file, _ids, _result

SHA = re.compile(r"[0-9a-f]{64}\Z")


def evaluate(report_file, report_sha, case_id, required, fmt="junit"):
    _ids(required)
    _inputs(report_sha, fmt)
    raw = _bounded_file(Path(report_file), 2_000_000)
    if sha(raw) != report_sha:
        raise FlowError("qa_test_report_hash_drift")
    return _checked(raw, report_sha, case_id, required, fmt)


def _inputs(report_sha, fmt):
    if not isinstance(report_sha, str) or not SHA.fullmatch(report_sha):
        raise FlowError("qa_test_report_sha256_required")
    if fmt not in {"junit", "trx"}:
        raise FlowError("qa_test_report_format_invalid")


def _checked(raw, digest, case_id, required, fmt):
    _counts, tree = parse_report_tree(raw, fmt)  # One bounded, DTD-free parse.
    entries = _entries(tree, fmt)
    _coverage(entries, required)
    result = _result(_checks(entries, digest, fmt), digest, case_id)
    return {**result, "source": "operator_supplied_local_test_report",
            "tests_executed_by_importer": False, "independently_authenticated": False}


def _entries(root, fmt):
    kind = "testcase" if fmt == "junit" else "UnitTestResult"
    return [_case(node, fmt) for node in root.iter()
            if localname(node.tag) == kind]


def _case(node, fmt):
    if fmt == "junit":
        title = node.attrib.get("name", "")
        prefix = node.attrib.get("classname", "")
        name = (prefix + "::" + title) if prefix else title
        states = {localname(child.tag) for child in node}
        return name, not states.intersection({"error", "failure", "skipped"})
    name = node.attrib.get("testName", "")
    return name, node.attrib.get("outcome", "").lower() == "passed"


def _coverage(entries, expected):
    names = [name for name, _ in entries]
    if any(not isinstance(x, str) or not x or len(x) > 120 for x in names):
        raise FlowError("qa_report_test_id_invalid")
    if len(set(names)) != len(names):
        raise FlowError("qa_report_duplicate_test_id")
    if len(names) != len(expected) or set(names) != set(expected):
        raise FlowError("qa_report_test_identity_mismatch")


def _checks(entries, digest, fmt):
    return [{"id": name, "passed": passed, "source_path": "pinned-" + fmt + "-report",
             "actual_sha256": digest, "operator": "test_report"}
            for name, passed in entries]
