"""Real file/QA fixture for v2 offline reproducibility, independent of Codex."""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "src"
sys.path.insert(0, str(SCRIPTS))

from agent_flow_core.contracts import FlowError, sha
from agent_flow_core.local_paired_fixture import create
from agent_flow_core.local_paired_scorecard import compare


class FrozenFixtureTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.file = create(self.root / "synthetic")

    def _result(self):
        return compare(self.file, sha(self.file.read_bytes()))

    def test_four_comparable_pairs_cover_all_outcome_classes(self):
        result = self._result()
        self.assertEqual(result["expected_pairs"], 4)
        self.assertEqual(result["comparable_pairs"], 4)
        self.assertEqual(result["outcomes"], {
            "both": 1, "direct_only": 1, "agent_flow_only": 1, "neither": 1})

    def test_synthetic_cost_unknown_and_call_count_zero(self):
        result = self._result()
        self.assertIsNone(result["direct"]["reported_cost_usd"]["total"])
        self.assertEqual(result["model_calls_by_comparator"], 0)
        self.assertFalse(result["independent_product_qa"])
        self.assertFalse(result["usage_independently_authenticated"])

    def test_paired_delta_and_durations_are_reproducible(self):
        result = self._result()
        self.assertEqual(result["pass_rate_delta_percentage_points"], 0.0)
        self.assertEqual(result["agent_flow"]["duration"]["samples"], 4)
        self.assertEqual(result["direct"]["duration"]["p95"], 4.0)
        self.assertEqual(len(result["paired_cases"]), 4)

    def test_second_directory_has_identical_input_bytes_and_score(self):
        other = create(self.root / "another")
        self.assertEqual(self.file.read_bytes(), other.read_bytes())
        comparison = compare(other, sha(other.read_bytes()))
        self.assertEqual(comparison["outcomes"], self._result()["outcomes"])
        self.assertEqual(comparison["suite_sha256"], self._result()["suite_sha256"])

    def test_duplicate_output_directory_is_not_overwritten(self):
        previous = self.file.read_bytes()
        with self.assertRaisesRegex(FlowError, "requires_new_directory"):
            create(self.file.parent)
        self.assertEqual(self.file.read_bytes(), previous)

    def test_wrong_frozen_output_is_drift_not_false_success(self):
        target = self.file.parent / "runs" / "alpha-1-direct" / "answer.txt"
        target.write_text("TAMPERED", encoding="utf-8")
        with self.assertRaisesRegex(FlowError, "evidence_sha_drift"):
            self._result()

    def test_fixture_cli_writes_actual_qa_files(self):
        folder = self.root / "cli"
        call = [sys.executable, "-B", "-m", "agent_flow_core.local_paired_fixture",
                "--out", str(folder)]
        result = subprocess.run(call, capture_output=True, text=True,
                                timeout=20, check=False, env=dict(os.environ, PYTHONPATH=str(SCRIPTS)))
        self._assert_cli(result, folder)

    def _assert_cli(self, result, folder):
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["result"]["comparable_pairs"], 4)
        self.assertTrue((folder / "reports" / "beta-2-direct.xml").is_file())


if __name__ == "__main__":
    unittest.main()
