"""Frozen v2 paired benchmark evaluates real local output bytes, without models."""
from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "src"
sys.path.insert(0, str(SCRIPTS))

from agent_flow_core.contracts import FlowError, sha
from agent_flow_core.local_paired_scorecard import FROZEN_VERSION, compare


class FrozenPairedTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self._sources()
        self.suite = self._suite()
        self.manifest = self.root / "suite.json"

    def _write(self, relative, body):
        path = self.root / relative
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_bytes(body.encode("utf-8"))
        return {"path": relative, "sha256": sha(path.read_bytes())}

    def _sources(self):
        self.input = self._write("inputs/request.txt", "Given fact: accepted")
        self.environment = self._write("environment.json", '{"runtime":"fixture"}')
        rules = {"version": "benchmark-declarative-qa.v1", "cases": {
            "case-one": [{"id": "ac", "path": "answer.txt", "operator": "contains",
                          "expected": "accepted"}]}}
        self.rubric = self._write("rubric.json", json.dumps(rules))

    def _one(self, arm):
        folder = "runs/" + arm
        output = self._write(folder + "/answer.txt", "ANSWER: accepted")
        report = self._write("reports/" + arm + ".xml",
                             '<testsuite><testcase name="ac"/></testsuite>')
        return {"case": "case-one", "repeat": 1, "arm": arm, "workspace": folder,
                "output": {"path": "answer.txt", "sha256": output["sha256"]},
                "report": dict(report, format="junit"), "usage": None}

    def _suite(self):
        return {"version": FROZEN_VERSION, "model_id": "synthetic-no-model",
                "provenance": "synthetic_fixture", "environment": self.environment,
                "rubric": self.rubric, "repetitions": 1,
                "cases": {"case-one": {"input": self.input, "expected_tests": ["ac"]}},
                "trials": [self._one(arm) for arm in ("direct", "agent_flow")]}

    def _compare(self):
        self.manifest.write_text(json.dumps(self.suite), encoding="utf-8")
        return compare(self.manifest, sha(self.manifest.read_bytes()))

    def test_pinned_input_output_hidden_qa_and_report_complete(self):
        result = self._compare()
        self.assertEqual(result["status"], "complete_pairs")
        self.assertTrue(result["local_qa_concordant"])
        self.assertEqual(result["comparable_pairs"], 1)
        self.assertEqual(result["outcomes"]["both"], 1)
        self.assertFalse(result["independent_product_qa"])
        self.assertEqual(len(result["trial_receipts"]), 2)

    def test_forged_passing_report_cannot_override_output_failure(self):
        bad = self._write("runs/agent_flow/answer.txt", "WRONG")
        self.suite["trials"][1]["output"]["sha256"] = bad["sha256"]
        outcome = self._compare()
        self.assertEqual(outcome["outcomes"]["direct_only"], 1)
        self.assertFalse(outcome["local_qa_concordant"])
        self.assertEqual(outcome["local_qa_disagreements"][0]["arm"], "agent_flow")

    def test_changed_output_without_receipt_update_fails_closed(self):
        self._write("runs/direct/answer.txt", "REPLACED")
        with self.assertRaisesRegex(FlowError, "paired_frozen_evidence_sha_drift"):
            self._compare()

    def test_changed_shared_input_fails_closed(self):
        self._write("inputs/request.txt", "CHANGED")
        with self.assertRaisesRegex(FlowError, "paired_frozen_evidence_sha_drift"):
            self._compare()

    def test_changed_hidden_rubric_fails_closed(self):
        self._write("rubric.json", '{"version":"changed"}')
        with self.assertRaisesRegex(FlowError, "paired_frozen_evidence_sha_drift"):
            self._compare()

    def test_missing_pair_does_not_look_completed(self):
        self.suite["trials"].pop()
        outcome = self._compare()
        self.assertEqual(outcome["status"], "incomplete_pair_coverage")
        self.assertEqual(outcome["comparable_pairs"], 0)

    def test_shared_trial_workspace_rejected(self):
        self.suite["trials"][1]["workspace"] = "runs/direct"
        with self.assertRaisesRegex(FlowError, "duplicate_trial_or_evidence"):
            self._compare()

    def test_report_reuse_rejected(self):
        self.suite["trials"][1]["report"] = self.suite["trials"][0]["report"]
        with self.assertRaisesRegex(FlowError, "duplicate_trial_or_evidence"):
            self._compare()

    def test_workspace_escape_rejected(self):
        self.suite["trials"][0]["workspace"] = "../private"
        with self.assertRaises(FlowError):
            self._compare()

    def test_invalid_usage_rejected(self):
        self.suite["trials"][0]["usage"] = {"source": "operator_report",
            "duration_seconds": 2.0, "model_calls": True, "input_tokens": None,
            "output_tokens": None, "cost_usd": None}
        with self.assertRaisesRegex(FlowError, "paired_usage_number_invalid"):
            self._compare()

    def test_missing_usage_is_null(self):
        result = self._compare()
        self.assertIsNone(result["agent_flow"]["reported_cost_usd"]["total"])
        self.assertIsNone(result["direct"]["duration"]["p95"])


if __name__ == "__main__":
    unittest.main()
