"""Source-pinned hidden rubric cannot be supplied or forged by the worker."""
from __future__ import annotations

import json
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BASE / "src"))

from agent_flow_core.contracts import FlowError, sha
from agent_flow_core.local_declarative_qa import VERSION, evaluate


class DeclarativeQaTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self._files()
        self._rules()

    def _files(self):
        self.workspace = self.root / "worker"
        self.workspace.mkdir()
        self.output = self.workspace / "result.txt"
        self.output.write_text("<secret>good result</secret>", encoding="utf-8")
        self.rubric = self.root / "private-rubric.json"

    def _rules(self):
        self.expected = ["ac-contains", "ac-exists", "ac-exact"]
        self.rules = [self._rule("ac-contains", "contains", "good result"),
                      self._rule("ac-exists", "exists", ""),
                      self._rule("ac-exact", "exact_text", "<secret>good result</secret>")]
        self.digest = self._seal()

    def _rule(self, name, operator, expected):
        return {"id": name, "path": "result.txt", "operator": operator,
                "expected": expected}

    def _seal(self):
        raw = json.dumps({"version": VERSION, "cases": {"review-task": self.rules}})
        self.rubric.write_text(raw, encoding="utf-8")
        return sha(self.rubric.read_bytes())

    def _check(self, digest=None, rubric=None):
        return evaluate(self.workspace, rubric or self.rubric, digest or self.digest,
                        "review-task", self.expected)

    def test_sha_pinned_three_operators_and_xml(self):
        result = self._check()
        self.assertEqual((result["passed"], result["failed"]), (3, 0))
        self.assertFalse(result["independent_product_qa"])
        self.assertEqual(len(ET.fromstring(result["xml"]).findall("testcase")), 3)
        self.assertNotIn(b"good result", result["xml"])

    def test_actual_failure_writes_failure_instead_of_pass(self):
        self.output.write_text("wrong", encoding="utf-8")
        result = self._check()
        self.assertEqual((result["passed"], result["failed"]), (1, 2))
        self.assertEqual(len(ET.fromstring(result["xml"]).findall(".//failure")), 2)

    def test_missing_output_is_failure_not_a_synthetic_qa_pass(self):
        self.output.unlink()
        result = self._check()
        self.assertEqual(result["failed"], 3)

    def test_changed_hidden_rubric_fails_closed(self):
        self.rules[0]["expected"] = "replacement"
        self._seal()
        with self.assertRaisesRegex(FlowError, "rubric_source_hash_drift"):
            self._check(digest="f" * 64)

    def test_rubric_inside_worker_workspace_is_forbidden(self):
        target = self.workspace / "rubric.json"
        target.write_bytes(self.rubric.read_bytes())
        with self.assertRaisesRegex(FlowError, "rubric_inside_worker_workspace"):
            self._check(rubric=target)

    def test_absolute_and_parent_traversal_is_rejected(self):
        for path in ("../secret", "C:/Windows/token", "\\\\server\\share"):
            with self.subTest(path=path):
                self.rules[0]["path"] = path
                digest = self._seal()
                with self.assertRaises(FlowError):
                    self._check(digest=digest)

    def test_undeclared_rule_or_operator_is_rejected(self):
        self.rules[0]["operator"] = "python"
        with self.assertRaisesRegex(FlowError, "qa_operator_not_allowed"):
            self._check(digest=self._seal())

    def test_empty_contains_does_not_trivially_pass(self):
        self.rules[0]["expected"] = ""
        with self.assertRaisesRegex(FlowError, "empty_contains"):
            self._check(digest=self._seal())

    def test_expected_acceptance_ids_must_match_exactly(self):
        self.expected[0] = "unrelated-ac"
        with self.assertRaisesRegex(FlowError, "identity_mismatch"):
            self._check()

    def test_hardlinked_output_is_not_read(self):
        mirror = self.workspace / "mirror.txt"
        try:
            import os
            os.link(self.output, mirror)
        except (OSError, NotImplementedError):
            self.skipTest("hardlinks unavailable on this Windows filesystem")
        with self.assertRaisesRegex(FlowError, "hardlink"):
            self._check()

    def test_overlong_output_is_rejected(self):
        self.output.write_bytes(b"x" * 1_000_001)
        with self.assertRaisesRegex(FlowError, "size_or_hardlink"):
            self._check()


if __name__ == "__main__":
    unittest.main()
