"""Bounded JUnit/TRX parser; saved reports are untrusted data, not authenticated execution."""
import xml.etree.ElementTree as ET
from .contracts import FlowError

def localname(tag: str) -> str:
    return tag.rsplit("}", 1)[-1]

def parse_report(raw: bytes, fmt: str) -> dict:
    return parse_report_tree(raw, fmt)[0]

def parse_report_tree(raw: bytes, fmt: str):
    tree = parse_xml_root(raw)
    result = _report_counts(tree, fmt)
    return _validated_report(result), tree

def parse_xml_root(raw: bytes):
    if not 1 <= len(raw) <= 2_000_000:
        raise FlowError("invalid_test_report_size")
    _forbid_xml_entities(raw)
    try:
        return ET.fromstring(raw)
    except ET.ParseError as exc:
        raise FlowError("test_report_not_valid_xml") from exc

def _forbid_xml_entities(raw):
    # XML permits UTF-16/UTF-32. Their ASCII declaration bytes contain NULs.
    normalized = raw.replace(b"\x00", b"").upper()
    if b"<!DOCTYPE" in normalized or b"<!ENTITY" in normalized:
        raise FlowError("xml_external_entities_forbidden")

def _report_counts(tree, fmt):
    if fmt == "junit":
        return _junit_counts(tree)
    elif fmt == "trx":
        return _trx_counts(tree)
    raise FlowError("unsupported_test_report_format")

def _junit_counts(tree):
    if localname(tree.tag) not in {"testsuite", "testsuites"}:
        raise FlowError("expected_junit_testsuite")
    cases = [node for node in tree.iter() if localname(node.tag) == "testcase"]
    statuses = [_junit_status(case) for case in cases]
    return len(cases), statuses.count("pass"), statuses.count("fail"), statuses.count("skip")

def _junit_status(case):
    outcomes = {localname(child.tag) for child in case}
    if "failure" in outcomes or "error" in outcomes:
        return "fail"
    return "skip" if "skipped" in outcomes else "pass"

def _trx_counts(tree):
    if localname(tree.tag) != "TestRun":
        raise FlowError("expected_dotnet_testrun")
    cases = [node for node in tree.iter() if localname(node.tag) == "UnitTestResult"]
    statuses = [_trx_status(row) for row in cases]
    return len(cases), statuses.count("pass"), statuses.count("fail"), statuses.count("skip")

def _trx_status(row):
    outcome = row.attrib.get("outcome", "").lower()
    if outcome == "passed":
        return "pass"
    return "fail" if outcome in {"failed", "error", "timeout", "aborted"} else "skip"

def _validated_report(counts):
    total, passed, failed, skipped = counts
    if total > 50_000 or not passed + failed:
        raise FlowError("no_executed_test_cases")
    return {"passed": passed, "failed": failed, "skipped": skipped,
            "executed": passed + failed}
