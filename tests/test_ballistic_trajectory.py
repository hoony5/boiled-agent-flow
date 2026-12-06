"""Deterministic trajectory contracts, independent of model execution."""
import itertools
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src"))
from agent_flow_core.ballistic_trajectory import Bounds, Task, Replay, project, conditional_window


def tasks():
    return {"a": Task(Bounds(2000, 3000)),
            "b": Task(Bounds(3000, 5000)),
            "c": Task(Bounds(1000, 2000), ("a", "b"))}


def update(status, attempts=0, enabled=True):
    return {"status": status, "attempts": attempts, "enabled": enabled}


def initialized():
    replay = Replay(tasks())
    replay.consume(1, 0, {tid: update("ready") for tid in tasks()})
    return replay


def run_a(replay):
    replay.consume(2, 0, {"a": update("running", 1)})
    return replay


def end_a(replay, at):
    replay.consume(3, at, {"a": update("verified", 1)})
    return replay


class TrajectoryTests(unittest.TestCase):
    def test_parallel_and_serial_windows(self):
        self.assertEqual(project(tasks(), initialized())["conditional_remaining_ms"],
                         {"lower": 4000, "upper": 7000})
        serial = project(tasks(), initialized(), serialization_edges=(("a", "b"),))
        self.assertEqual(serial["conditional_remaining_ms"], {"lower": 6000, "upper": 10000})

    def test_bounds_match_enumerated_duration_endpoints(self):
        for serial in (False, True):
            values = [(a + b if serial else max(a, b)) + c
                      for a, b, c in itertools.product((2000, 3000), (3000, 5000), (1000, 2000))]
            edges = (("a", "b"),) if serial else ()
            result = project(tasks(), initialized(), serialization_edges=edges)
            self.assertEqual(result["conditional_remaining_ms"], {"lower": min(values), "upper": max(values)})

    def test_early_acceptance_updates_remaining(self):
        replay = end_a(run_a(initialized()), 1500)
        result = project(tasks(), replay)
        self.assertEqual(result["tasks"]["a"]["remaining_duration_ms"], {"lower": 0, "upper": 0})
        self.assertEqual(result["conditional_remaining_ms"], {"lower": 4000, "upper": 7000})
        self.assertEqual(result["calibration"]["samples"]["a"]["outside_ms"], 500)

    def test_running_duration_counts_elapsed(self):
        result = project(tasks(), run_a(initialized()), as_of_ms=1000)
        self.assertEqual(result["tasks"]["a"]["remaining_duration_ms"], {"lower": 1000, "upper": 2000})

    def test_overrun_propagates_unknown(self):
        result = project(tasks(), run_a(initialized()), as_of_ms=3000)
        self.assertIsNone(result["tasks"]["a"]["remaining_duration_ms"]["upper"])
        self.assertIsNone(result["tasks"]["c"]["window_ms"]["latest_finish"])
        self.assertIsNone(result["conditional_remaining_ms"]["upper"])

    def test_submitted_is_not_accepted(self):
        replay = run_a(initialized())
        replay.consume(3, 1000, {"a": update("submitted", 1)})
        result = project(tasks(), replay)
        self.assertEqual(result["host_verified_tasks"], 0)
        self.assertIsNone(result["conditional_remaining_ms"]["upper"])

    def test_pause_and_retry_invalidate_duration(self):
        replay = run_a(initialized())
        replay.consume(3, 1000, {"a": update("paused", 1)})
        replay.consume(4, 1500, {"a": update("running", 1)})
        result = project(tasks(), replay)
        self.assertIsNone(result["tasks"]["a"]["remaining_duration_ms"]["upper"])

    def test_clock_regression_does_not_invent_time(self):
        replay = initialized()
        replay.consume(2, 1000, {"a": update("running", 1)})
        replay.consume(3, 999, {})
        result = project(tasks(), replay)
        self.assertFalse(result["clock_reliable"])
        self.assertIsNone(result["tasks"]["a"]["remaining_duration_ms"]["upper"])

    def test_replay_digest_is_deterministic(self):
        a = project(tasks(), end_a(run_a(initialized()), 2500))
        b = project(dict(reversed(list(tasks().items()))), end_a(run_a(initialized()), 2500))
        self.assertEqual(a, b)
        self.assertEqual(a["calibration"]["covered"], 1)
        self.assertFalse(a["all_tasks_host_verified"])

    def test_reject_gap_duplicate_and_unknown_task(self):
        replay = initialized()
        for seq, rows in ((1, {}), (3, {}), (2, {"x": update("ready")})):
            with self.subTest(seq=seq, rows=rows), self.assertRaises(ValueError):
                replay.consume(seq, 0, rows)
        self.assertEqual(replay.seq, 1)

    def test_cycle_and_missing_dependency_rejected(self):
        for edges in ((("c", "a"),), (("x", "a"),), (("a", "a"),)):
            with self.subTest(edges=edges), self.assertRaises(ValueError):
                project(tasks(), initialized(), serialization_edges=edges)

    def test_hold_and_unbounded_duration_propagate(self):
        for task in (Task(Bounds(0, None)), Task(Bounds(2000, 3000), held=True)):
            graph = dict(tasks(), a=task)
            result = project(graph, initialized())
            self.assertIsNone(result["tasks"]["c"]["window_ms"]["latest_finish"])

    def test_invalid_duration_types(self):
        for lower, upper in ((-1, 1), (2, 1), (True, 1), (1, 1.5)):
            with self.subTest(lower=lower, upper=upper), self.assertRaises(ValueError):
                Bounds(lower, upper)

    def test_interval_helper_preserves_legacy_minute_values(self):
        parents = [{"earliest_finish": 1.25, "latest_finish": 3.5}]
        expected = {"earliest_start": 1.25, "latest_start": 3.5,
                    "earliest_finish": 2.0, "latest_finish": 5.0}
        self.assertEqual(conditional_window({"lower": .75, "upper": 1.5}, parents), expected)

    def test_reopening_is_not_timing_evidence(self):
        replay = end_a(run_a(initialized()), 2500)
        replay.consume(4, 3000, {"a": update("running", 2)})
        result = project(tasks(), replay)
        self.assertEqual(result["host_verified_tasks"], 0)
        self.assertEqual(result["calibration"]["count"], 0)
        self.assertIsNone(result["conditional_remaining_ms"]["upper"])


if __name__ == "__main__":
    unittest.main()
