"""Independent checks for bounded-lane scheduling and evidence-only calibration."""
from pathlib import Path
import itertools
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src"))
from agent_flow_core.ballistic_trajectory import Bounds, Task, Replay, project
from agent_flow_core.ballistic_capacity import compare, schedule
from agent_flow_core.ballistic_calibration import Sample, adjusted, fit, fit_empirical


def fixture():
    return {"a": Task(Bounds(2, 3)), "b": Task(Bounds(3, 5)),
            "c": Task(Bounds(1, 2), ("a", "b"))}


class CapacityTests(unittest.TestCase):
    def test_one_vs_two_is_same_work(self):
        result = compare(fixture(), 2)
        self.assertTrue(result["same_task_contract"])
        self.assertEqual(result["serial"]["selected"]["window_ms"], {"lower": 6, "upper": 10})
        self.assertEqual(result["scaled"]["selected"]["window_ms"], {"lower": 4, "upper": 7})

    def test_fixed_conflict_order_is_preserved(self):
        result = schedule(fixture(), 8, serialization_edges=(("b", "a"),))
        self.assertEqual(result["selected"]["window_ms"], {"lower": 6, "upper": 10})
        self.assertIn(["b", "a"], result["selected"]["serialization_edges"])

    def test_reproducible_with_reversed_dictionary(self):
        self.assertEqual(schedule(fixture(), 2),
                         schedule(dict(reversed(list(fixture().items()))), 2))

    def test_capacity_respects_all_tasks_and_lane_count(self):
        tasks = {str(i): Task(Bounds(2, 3)) for i in range(19)}
        selected = schedule(tasks, 4)["selected"]
        lanes = selected["lanes"]
        self.assertLessEqual(len(lanes), 4)
        self.assertCountEqual(list(itertools.chain.from_iterable(lanes)), list(tasks))
        self._check_windows(selected)

    def _check_windows(self, selected):
        rows = selected["tasks"]
        for before, after in selected["serialization_edges"]:
            self.assertGreaterEqual(rows[after]["earliest_start"], rows[before]["earliest_finish"])
            self.assertGreaterEqual(rows[after]["latest_start"], rows[before]["latest_finish"])

    def test_unknown_does_not_turn_into_finite_time(self):
        tasks = fixture()
        tasks["a"] = Task(Bounds(2, None))
        self.assertIsNone(schedule(tasks, 2)["selected"]["window_ms"]["upper"])

    def test_held_task_remains_unknown(self):
        tasks = fixture()
        tasks["b"] = Task(Bounds(3, 5), held=True)
        result = schedule(tasks, 2)
        self.assertIn("b", result["unknown_or_held"])
        self.assertIsNone(result["selected"]["window_ms"]["upper"])

    def test_reject_invalid_capacity_and_cycles(self):
        for workers in (0, -1, True, 1.5):
            with self.subTest(workers=workers), self.assertRaises(ValueError):
                schedule(fixture(), workers)
        with self.assertRaises(ValueError):
            schedule(fixture(), 2, serialization_edges=(("c", "a"),))

    def test_large_worker_count_capped_by_tasks(self):
        result = schedule(fixture(), 10**9)
        self.assertLessEqual(len(result["selected"]["lanes"]), 3)

    def test_heuristic_never_worse_than_serial_upper(self):
        for workers in (1, 2, 3, 6):
            result = compare(fixture(), workers)
            self.assertLessEqual(result["scaled"]["selected"]["window_ms"]["upper"],
                                 result["serial"]["selected"]["window_ms"]["upper"])


def sample(run, ms, cohort="same", task="job"):
    return Sample(str(run), task, cohort, ("%064x" % run), Bounds(10, 20), ms)


class CalibrationTests(unittest.TestCase):
    def test_heldout_is_not_used_to_fit(self):
        result = fit([sample(1, 5), sample(2, 26)], [sample(3, 40)], cohort="same")
        self.assertEqual(result["correction"], {"lower_expansion_ms": 5, "upper_expansion_ms": 6})
        self.assertEqual(result["holdout_adjusted"]["covered"], 0)
        self.assertEqual(result["holdout_adjusted"]["total_outside_ms"], 14)

    def test_improvement_report_uses_same_holdout(self):
        result = fit([sample(1, 5), sample(2, 26)], [sample(3, 25)], cohort="same")
        self.assertEqual(result["holdout_baseline"]["covered"], 0)
        self.assertEqual(result["holdout_adjusted"]["covered"], 1)
        self.assertIsNone(result["statistical_confidence"])
        self.assertFalse(result["automatic_plan_revision"])

    def test_run_overlap_and_mixed_cohort_fail_closed(self):
        with self.assertRaisesRegex(ValueError, "leakage"):
            fit([sample(1, 5)], [sample(1, 12, task="other")], cohort="same")
        with self.assertRaisesRegex(ValueError, "cohort"):
            fit([sample(1, 5)], [sample(2, 12, "different")], cohort="same")

    def test_duplicate_cannot_inflate_distinct_run_count(self):
        row = sample(1, 25)
        result = fit([row, row], [sample(2, 12)], cohort="same")
        self.assertEqual(result["training"]["count"], 1)
        self.assertIsNone(result["correction"])
        self.assertEqual(result["status"], "INSUFFICIENT_EVIDENCE")

    def test_conflicting_duplicate_rejected(self):
        with self.assertRaisesRegex(ValueError, "duplicate"):
            fit([sample(1, 5), sample(1, 6)], [sample(2, 12)], cohort="same")

    def test_adjustment_never_shrinks_or_fills_unknown(self):
        self.assertEqual(adjusted(Bounds(2, None), {"lower_expansion_ms": 4,
                                                   "upper_expansion_ms": 8}), Bounds(0, None))
        with self.assertRaises(ValueError):
            adjusted(Bounds(2, 3), {"lower_expansion_ms": -1, "upper_expansion_ms": 1})

    def test_empirical_training_only_candidate_is_not_execution_authority(self):
        train = [sample(i, value) for i, value in enumerate([14, 15, 16] * 3, 1)]
        holdout = [sample(10, 16), sample(11, 14)]
        result = fit_empirical(train, holdout, cohort="same",
                               target_per_mille=900, measurement_resolution_ms=1)
        self.assertEqual(result["training_median_ms"], 15)
        self.assertEqual(result["candidate"]["bounds_ms"], {"lower": 13, "upper": 17})
        self.assertEqual(result["status"], "CANDIDATE_NARROWER_WITH_HOLDOUT_COVERAGE")
        self.assertFalse(result["execution_authorized"])
        self.assertFalse(result["automatic_plan_revision"])
        self.assertIsNone(result["statistical_confidence"])
        changed = fit_empirical(train, [sample(10, 100)], cohort="same",
                                target_per_mille=900, measurement_resolution_ms=1)
        self.assertEqual(changed["candidate"]["bounds_ms"], result["candidate"]["bounds_ms"])
        self.assertEqual(changed["status"], "CANDIDATE_NOT_VALIDATED_ON_HOLDOUT")

    def test_empirical_requires_independent_exact_task_and_rank_evidence(self):
        result = fit_empirical([sample(1, 15)], [sample(2, 15)], cohort="same",
                               target_per_mille=900, measurement_resolution_ms=1)
        self.assertIsNone(result["candidate"])
        self.assertEqual(result["status"], "INSUFFICIENT_RANK_EVIDENCE")
        for holdout in ([sample(1, 15)], [sample(2, 15, task="other")]):
            with self.assertRaises(ValueError):
                fit_empirical([sample(1, 15)], holdout, cohort="same",
                              target_per_mille=900, measurement_resolution_ms=1)


if __name__ == "__main__":
    unittest.main()
