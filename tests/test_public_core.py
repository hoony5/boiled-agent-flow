from pathlib import Path
import os
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src"))

from agent_flow_core import FlowError, sha
from agent_flow_core.dependency_graph import validate_dependencies
from agent_flow_core.queue_relay_fencing import new_assignment, validate, is_current, require_actor
from agent_flow_core.run_artifact import read_artifact


class DependencyTests(unittest.TestCase):
    def test_diamond_is_valid(self):
        self.assertIsNone(validate_dependencies({
            "a": {"depends_on": []}, "b": {"depends_on": ["a"]},
            "c": {"depends_on": ["a"]}, "d": {"depends_on": ["b", "c"]},
        }))

    def test_missing_self_cycle_and_duplicate(self):
        for tasks in (
            {"a": {"depends_on": ["missing"]}},
            {"a": {"depends_on": ["a"]}},
            {"a": {"depends_on": ["b"]}, "b": {"depends_on": ["a"]}},
            {"a": {"depends_on": []}, "b": {"depends_on": ["a", "a"]}},
            {"a": {"depends_on": "b"}},
        ):
            with self.subTest(tasks=tasks), self.assertRaises(FlowError):
                validate_dependencies(tasks)


class FencingTests(unittest.TestCase):
    def test_reassignment_fences_old_ack(self):
        q = {"relay_fenced": True, "job_id": "example", "position": 0}
        first = new_assignment(q, "task", "worker", [], "0" * 64)
        q["relay_assignment"] = first
        validate(q, first)
        self.assertTrue(is_current(q, first))
        second = new_assignment(q, "task", "worker", [], "0" * 64)
        q["relay_assignment"] = second
        self.assertEqual(second["generation"], first["generation"] + 1)
        self.assertFalse(is_current(q, first))
        with self.assertRaises(FlowError):
            validate(q, first)
        with self.assertRaises(FlowError):
            require_actor(q, first["actor"])
        validate(q, second)
        require_actor(q, second["actor"])

    def test_modified_ticket_fails_integrity(self):
        q = {"relay_fenced": True, "job_id": "example", "position": 0}
        ticket = new_assignment(q, "task", "worker", [], "0" * 64)
        q["relay_assignment"] = ticket
        bad = dict(ticket, job_id="changed")
        self.assertFalse(is_current(q, bad))
        with self.assertRaises(FlowError):
            validate(q, bad)


class ArtifactTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.run = Path(temp.name) / "run"
        self.artifacts = self.run / "artifacts"
        self.artifacts.mkdir(parents=True)
        self.file = self.artifacts / "answer.txt"
        self.file.write_bytes(b"answer")

    def test_read_exact_bytes_and_hash(self):
        content = bytes(range(256))
        self.file.write_bytes(content)
        receipt, raw = read_artifact(self.run, "answer.txt")
        self.assertEqual(raw, content)
        self.assertEqual(receipt, {"path": "answer.txt", "size": 256, "sha256": sha(content)})

    def test_pinned_json_snapshot_rejects_drift_and_duplicate_keys(self):
        content = b'{"n":9007199254740993}\r\n'
        self.file.write_bytes(content)
        receipt = {"path": "answer.txt", "size": len(content), "sha256": sha(content)}
        self.assertEqual(read_artifact(self.run, "answer.txt", expected=receipt,
                                       strict_json=True), (receipt, content))
        self.file.write_bytes(b'{"n":2}')
        with self.assertRaisesRegex(FlowError, "artifact_receipt_drift"):
            read_artifact(self.run, "answer.txt", expected=receipt, strict_json=True)
        self.file.write_bytes(b'{"n":1,"n":2}')
        with self.assertRaisesRegex(FlowError, "duplicate_json_field"):
            read_artifact(self.run, "answer.txt", strict_json=True)

    def test_traversal_and_sensitive_names(self):
        for path in ("../secret", "/absolute", "a/../answer.txt", ".env", "a//b", "missing.txt"):
            with self.subTest(path=path), self.assertRaises(FlowError):
                read_artifact(self.run, path)

    def test_hardlink_is_rejected(self):
        other = self.artifacts / "linked.txt"
        try:
            os.link(self.file, other)
        except OSError:
            self.skipTest("hardlinks unavailable on this filesystem")
        with self.assertRaises(FlowError):
            read_artifact(self.run, "linked.txt")
