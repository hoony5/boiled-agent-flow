"""Independent bounded-search oracle and remaining-capacity regression."""
from itertools import permutations, product
from pathlib import Path
import random
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src"))
from agent_flow_core.ballistic_trajectory import Bounds, Task, Replay
from agent_flow_core.ballistic_capacity import optimize
from agent_flow_core.ballistic_remaining import remaining
from agent_flow_core.ballistic_calibration import Sample, fit_ranked


def partition_case():
    return {str(i): Task(Bounds(d, d)) for i, d in enumerate((8, 7, 6, 5, 4))}


def _valid_order(order, tasks):
    pos = {tid: i for i, tid in enumerate(order)}
    return all(pos[p] < pos[tid] for tid, task in tasks.items() for p in task.depends_on)


def _oracle_lane_time(tasks, order, assignment, workers):
    slots = [0]*workers
    completed = {}
    for tid, slot in zip(order, assignment):
        start = max([slots[slot], *(completed[p] for p in tasks[tid].depends_on)])
        slots[slot] = completed[tid] = start+tasks[tid].duration.upper
    return max(slots)


def _oracle(tasks, workers):
    return min(_oracle_lane_time(tasks, order, assignment, workers)
               for order in permutations(tasks) if _valid_order(order, tasks)
               for assignment in product(range(workers), repeat=len(tasks)))


def _seed_case(seed):
    rng = random.Random(seed)
    tasks = {}
    for i in range(5):
        deps = tuple(p for p in tasks if rng.randrange(3) == 0)
        tasks[str(i)] = Task(Bounds(0, rng.randrange(1, 11)), deps)
    return tasks


class SearchTests(unittest.TestCase):
    def test_exact_improves_greedy_partition(self):
        result = optimize(partition_case(), 2)
        self.assertEqual(result["candidate_windows_ms"]["critical_tail"]["upper"], 17)
        self.assertEqual(result["selected"]["window_ms"]["upper"], 15)
        self.assertTrue(result["optimality_proven"])

    def test_budget_never_claims_unproved_optimality(self):
        result = optimize(partition_case(), 2, node_budget=1)
        proof = result["optimization"]
        self.assertFalse(result["optimality_proven"])
        self.assertEqual(proof["termination"], "BUDGET")
        self.assertEqual(proof["objective_lower_ms"], 15)
        self.assertEqual(proof["objective_upper_ms"], 17)

    def test_against_independent_enumeration(self):
        for seed in range(24):
            tasks = _seed_case(seed)
            with self.subTest(seed=seed):
                result = optimize(tasks, 2, node_budget=50_000)
                self.assertTrue(result["optimality_proven"])
                self.assertEqual(result["selected"]["window_ms"]["upper"], _oracle(tasks, 2))

    def test_unknown_never_proves_finite_optimum(self):
        tasks = {"a": Task(Bounds(1, None))}
        result = optimize(tasks, 4)
        self.assertIsNone(result["selected"]["window_ms"]["upper"])
        self.assertFalse(result["optimality_proven"])

    def test_serial_bound_proves_without_search(self):
        result = optimize(partition_case(), 1, node_budget=0)
        self.assertTrue(result["optimality_proven"])
        self.assertEqual(result["optimization"]["objective_lower_ms"], 30)
        self.assertEqual(result["optimization"]["visited_nodes"], 0)

    def test_search_budget_validation(self):
        for value in (-1, True, 50_001):
            with self.assertRaises(ValueError):
                optimize(partition_case(), 2, node_budget=value)


def update(status, attempts=0):
    return {"status": status, "attempts": attempts, "enabled": True}


def initial(tasks):
    r = Replay(tasks)
    r.consume(1, 0, {tid: update("ready") for tid in tasks})
    return r


def remaining_fixture():
    return {"a": Task(Bounds(4, 6)), "b": Task(Bounds(3, 5)),
            "c": Task(Bounds(1, 2), ("a", "b"))}


def running(tasks):
    r = initial(tasks)
    r.consume(2, 0, {"a": update("running", 1), "b": update("running", 1)})
    return r


class RemainingTests(unittest.TestCase):
    def test_active_lanes_reserved_and_observed_elapsed_subtracted(self):
        tasks = remaining_fixture()
        r = running(tasks)
        result = remaining(tasks, r, 2, as_of_ms=2)
        self.assertEqual(result["occupied_tasks"], ["a", "b"])
        self.assertEqual({lane[0] for lane in result["selected"]["lanes"]}, {"a", "b"})
        self.assertEqual(result["selected"]["window_ms"], {"lower": 3, "upper": 6})

    def test_cannot_hypothetically_remove_running_slot(self):
        tasks = remaining_fixture()
        result = remaining(tasks, running(tasks), 1)
        self.assertTrue(result["observed_running_exceeds_capacity"])
        self.assertIsNone(result["selected"])

    def test_paused_task_has_unknown_occupancy(self):
        tasks = remaining_fixture()
        r = running(tasks)
        r.consume(3, 1, {"a": update("paused", 1)})
        result = remaining(tasks, r, 2)
        self.assertEqual(result["status"], "BLOCKED")
        self.assertIn("a", result["blockers"])

    def test_completed_task_not_replanned(self):
        tasks = remaining_fixture()
        r = running(tasks)
        r.consume(3, 4, {"a": update("verified", 1)})
        result = remaining(tasks, r, 1)
        self.assertEqual(result["remaining_task_count"], 2)
        self.assertEqual(result["selected"]["lanes"], [["b", "c"]])

    def test_active_conflict_is_blocked_not_rescheduled(self):
        tasks = remaining_fixture()
        result = remaining(tasks, running(tasks), 2, serialization_edges=(("a", "b"),))
        self.assertIn("b", result["blockers"])
        self.assertIsNone(result["selected"])

    def test_overrun_keeps_slot_and_unknown_bound(self):
        tasks = remaining_fixture()
        result = remaining(tasks, running(tasks), 2, as_of_ms=8)
        self.assertEqual(result["occupied_tasks"], ["a", "b"])
        self.assertIsNone(result["selected"]["window_ms"]["upper"])

    def test_all_verified_is_zero_not_blocked(self):
        tasks = remaining_fixture()
        r = initial(tasks)
        r.consume(2, 1, {tid: update("verified", 1) for tid in tasks})
        result = remaining(tasks, r, 1)
        self.assertEqual(result["selected"]["window_ms"], {"lower": 0, "upper": 0})
        self.assertEqual(result["remaining_task_count"], 0)


def sample(i, ms, task="job", run=None):
    return Sample(str(i) if run is None else run, task, "cohort",
                  "%064x" % i, Bounds(10, 20), ms)


class RankedTests(unittest.TestCase):
    def test_nine_runs_required_for_ninety_percent_rank(self):
        train = [sample(i, 21) for i in range(1, 9)]
        result = fit_ranked(train, [sample(10, 22)], cohort="cohort")
        self.assertEqual(result["status"], "INSUFFICIENT_RANK_EVIDENCE")
        self.assertIsNone(result["correction"])
        self.assertIsNone(result["holdout_adjusted"])

    def test_ranked_calibration_is_train_only(self):
        train = [sample(i, 20+i) for i in range(1, 10)]
        result = fit_ranked(train, [sample(10, 40)], cohort="cohort")
        self.assertEqual(result["rank"], 9)
        self.assertEqual(result["correction"]["upper_expansion_ms"], 9)
        self.assertEqual(result["holdout_adjusted"]["total_outside_ms"], 11)
        self.assertFalse(result["exchangeability_verified"])

    def test_multiple_tasks_in_one_run_do_not_inflate_rank(self):
        train = [sample(i, 21, task=str(i), run="same") for i in range(1, 10)]
        result = fit_ranked(train, [sample(10, 22)], cohort="cohort")
        self.assertIsNone(result["correction"])

    def test_cross_partition_source_reuse_rejected(self):
        with self.assertRaisesRegex(ValueError, "source_leakage"):
            fit_ranked([sample(1, 21)], [sample(1, 22, run="test")], cohort="cohort")

    def test_same_evidence_cannot_inflate_training_run_count(self):
        with self.assertRaisesRegex(ValueError, "source_identity_conflict"):
            fit_ranked([sample(1, 21), sample(1, 21, run="other")],
                       [sample(2, 22)], cohort="cohort")

    def test_ranked_width_report(self):
        result = fit_ranked([sample(i, 20+i) for i in range(1, 10)],
                            [sample(10, 27)], cohort="cohort")
        self.assertEqual(result["holdout_total_width_ms"], {"baseline": 10, "adjusted": 28})
        self.assertEqual(result["holdout_adjusted"]["covered"], 1)


if __name__ == "__main__":
    unittest.main()
