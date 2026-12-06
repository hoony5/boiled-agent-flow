"""Rust-backed pinned JUnit/TRX QA."""
from .evidence_native import native


def evaluate(report_file, report_sha, case_id, required, fmt="junit"):
    result = native("qa_report", report_file=str(report_file), report_sha=report_sha,
                    case_id=case_id, required=required, fmt=fmt)
    return {**result, "xml": result["xml"].encode("utf-8")}
