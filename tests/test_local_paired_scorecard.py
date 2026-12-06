"""Offline paired benchmark: frozen reports, missing-cost honesty and no live calls."""
from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BASE / "src"))

from agent_flow_core.contracts import FlowError, sha
from agent_flow_core.local_paired_scorecard import VERSION, compare


class LocalPairedScorecardTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.suite_file = self.root / "suite.json"
        self._reports()
        self.suite = self._suite()
        self._seal()

    def _reports(self):
        self.success = self._report("pass.xml", False)
        self.failure = self._report("fail.xml", True)

    def _report(self, name, fail):
        path = self.root / name
        failed = '<failure message="failed"/>' if fail else ""
        xml = '<testsuite><testcase name="ac-one"/><testcase name="ac-two">'
        path.write_text(xml + failed + '</testcase></testsuite>', encoding="utf-8")
        return {"path": name, "sha256": sha(path.read_bytes()), "format": "junit"}

    def _usage(self, arm):
        return {"source": "operator_report", "duration_seconds": 2.0 if arm == "direct" else 1.0,
                "model_calls": 1, "input_tokens": 100, "output_tokens": 20,
                "cost_usd": 0.01 if arm == "direct" else 0.02}

    def _trial(self, repeat, arm, *, failed=False):
        return {"case": "case-one", "repeat": repeat, "arm": arm,
                "report": self.failure if failed else self.success, "usage": self._usage(arm)}

    def _suite(self):
        trials = [self._trial(r, arm, failed=(r == 2 and arm == "agent_flow"))
                  for r in (1, 2) for arm in ("direct", "agent_flow")]
        return {"version": VERSION, "cases": {"case-one": ["ac-one", "ac-two"]},
                "repetitions": 2, "trials": trials}

    def _seal(self):
        self.suite_file.write_text(json.dumps(self.suite), encoding="utf-8")
        self.pinned = sha(self.suite_file.read_bytes())

    def _compare(self):
        self._seal()
        return compare(self.suite_file, self.pinned)

    def test_paired_outcomes_and_usage_are_reproducible(self):
        result = self._compare()
        self.assertEqual((result["status"], result["comparable_pairs"]),
                         ("complete_pairs", 2))
        self._outcome_counts(result)

    def _outcome_counts(self, result):
        self.assertEqual(result["outcomes"]["direct_only"], 1)
        self.assertEqual(result["direct"]["pass_rate_percent"], 100)
        self.assertEqual(result["agent_flow"]["pass_rate_percent"], 50)
        self.assertEqual(result["agent_flow"]["reported_cost_usd"]["total"], 0.04)
        self.assertEqual(result["model_calls_by_comparator"], 0)
        self.assertFalse(result["independent_product_qa"])

    def test_each_trial_has_pinned_output_provenance(self):
        rows = self._compare()["trial_receipts"]
        self.assertEqual(len(rows), 4)
        self.assertEqual({r["qa_sha256"] for r in rows},
                         {self.success["sha256"], self.failure["sha256"]})
        self.assertTrue(all(r["source"] == "operator_report" for r in rows))

    def test_missing_pair_never_becomes_completed_pair(self):
        self.suite["trials"].pop()
        result = self._compare()
        self.assertEqual(result["status"], "incomplete_pair_coverage")
        self.assertEqual(result["comparable_pairs"], 1)
        self.assertEqual(result["incomplete_pairs"][0]["missing"], ["agent_flow"])

    def test_cost_unreported_is_unknown_not_zero(self):
        self.suite["trials"][0]["usage"] = None
        result = self._compare()
        self.assertEqual(result["direct"]["reported_cost_usd"]["samples"], 1)
        self.assertIsNone(result["direct"]["reported_cost_usd"]["total"])
        self.assertIsNone(result["agent_flow"]["reported_cost_usd"]["total"])

    def test_suite_sha_drift_rejected(self):
        before = self.pinned
        self.suite["repetitions"] = 3
        self._seal()
        with self.assertRaisesRegex(FlowError, "paired_suite_sha_changed"):
            compare(self.suite_file, before)

    def test_report_sha_drift_rejected(self):
        (self.root / "pass.xml").write_text("<testsuite/>", encoding="utf-8")
        with self.assertRaisesRegex(FlowError, "qa_test_report_hash_drift"):
            self._compare()

    def test_report_with_unexpected_acceptance_case_rejected(self):
        self.suite["cases"]["case-one"] = ["ac-one", "wrong-id"]
        with self.assertRaisesRegex(FlowError, "qa_report_test_identity_mismatch"):
            self._compare()

    def test_duplicate_pair_rejected(self):
        self.suite["trials"].append(dict(self.suite["trials"][0]))
        with self.assertRaisesRegex(FlowError, "paired_duplicate_trial"):
            self._compare()

    def test_non_integer_model_calls_rejected(self):
        self.suite["trials"][0]["usage"]["model_calls"] = 0.5
        with self.assertRaisesRegex(FlowError, "paired_usage_number_invalid"):
            self._compare()

    def test_negative_or_boolean_usage_rejected(self):
        for invalid in (-1, True, "1"):
            with self.subTest(invalid=invalid):
                self.suite["trials"][0]["usage"]["cost_usd"] = invalid
                with self.assertRaisesRegex(FlowError, "paired_usage_number_invalid"):
                    self._compare()

    def test_unknown_arm_and_repeat_rejected(self):
        for field, invalid in (("arm", "third"), ("repeat", True)):
            with self.subTest(field=field):
                self.suite["trials"][0][field] = invalid
                with self.assertRaises(FlowError):
                    self._compare()
                self.suite = self._suite()

    def test_report_path_cannot_leave_suite_folder(self):
        self.suite["trials"][0]["report"]["path"] = "../outside.xml"
        with self.assertRaises(FlowError):
            self._compare()


if __name__ == "__main__":
    unittest.main()
