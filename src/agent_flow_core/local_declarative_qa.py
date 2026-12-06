"""Rust-backed declarative QA and bounded read helpers."""
from base64 import b64decode
from .evidence_native import native

VERSION = "benchmark-declarative-qa.v1"


def evaluate(workspace, rubric_file, rubric_sha, case_id, required):
    result = native("qa_declarative", workspace=str(workspace), rubric_file=str(rubric_file),
                    rubric_sha=rubric_sha, case_id=case_id, required=required)
    return {**result, "xml": result["xml"].encode("utf-8")}


def _bounded_file(path, maximum):
    return b64decode(native("qa_read", path=str(path), maximum=maximum))


def _ids(expected):
    native("qa_ids", required=expected)
