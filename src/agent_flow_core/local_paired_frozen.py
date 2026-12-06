"""Compatibility entry point for the frozen paired evaluator.

The supplied suite must match the SHA-pinned suite.json under root.
Use local_paired_scorecard.compare for a differently named manifest.
"""
from pathlib import Path
import json
from .local_declarative_qa import _bounded_file
from .contracts import FlowError, sha
from .local_paired_scorecard import compare


def compare_frozen(root, suite, pinned):
    path = Path(root) / "suite.json"
    raw = _bounded_file(path, 2_000_000)
    if sha(raw) != pinned or json.loads(raw) != suite:
        raise FlowError("paired_suite_sha_changed")
    return compare(path, pinned)
