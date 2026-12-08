"""Real ABI tests: no network, subprocess or provider credentials."""
import io
import json
import unittest

from evidence_rag import _sse
from evidence_rag.errors import EvidenceRagError


def frame(value):
    return b"data: " + json.dumps(value).encode() + b"\n\n"


def completed():
    return frame({"type": "response.completed", "response": {"status": "completed"}})


class NativeSseTests(unittest.TestCase):
    def test_clock_samples_and_private_delta(self):
        data = frame({"type": "response.output_text.delta", "delta": "private", "sequence_number": 1})
        ticks = iter([0.0, .025, .050, .075])
        final, summary = _sse.consume(io.BytesIO(data + completed()), lambda: next(ticks))
        self._assert_summary(final, summary)

    def _assert_summary(self, final, summary):
        self.assertEqual(final, {"status": "completed"})
        self.assertEqual(summary["first_output_ms"], 25)
        self.assertEqual(summary["elapsed_ms"], 75)
        self.assertEqual(summary["delta_utf8_bytes"], 7)
        self.assertNotIn("private", json.dumps(summary))

    def test_lazy_iterator_and_done_do_not_read_ahead(self):
        def source():
            yield from io.BytesIO(completed() + b"data: [DONE]\n\n")
            raise AssertionError("read beyond DONE")
        events = _sse.events(source())
        self.assertEqual(next(events)["type"], "response.completed")
        self.assertEqual(list(events), [])

    def test_host_read_failure_is_not_swallowed(self):
        def source():
            yield b"data: {"
            raise TimeoutError("host deadline")
        with self.assertRaisesRegex(TimeoutError, "host deadline"):
            _sse.consume(source(), lambda: 0.0)

    def test_host_clock_failure_is_not_swallowed(self):
        ticks = iter([0.0])
        with self.assertRaises(StopIteration):
            _sse.consume(io.BytesIO(completed()), lambda: next(ticks))

    def test_non_bytes_and_truncated_frame(self):
        with self.assertRaisesRegex(EvidenceRagError, "bytes_required"):
            list(_sse.events(["data: {}"]))
        with self.assertRaisesRegex(EvidenceRagError, "truncated_frame"):
            list(_sse.events([b"data: {"]))

    def test_large_event_does_not_use_json_request_transport(self):
        value = {"type": "response.created", "content": "x" * 2_000_000}
        self.assertEqual(list(_sse.events(io.BytesIO(frame(value)))), [value])

    def test_terminal_failure_is_redacted_and_stops_reading(self):
        def source():
            yield from io.BytesIO(frame({"type": "response.failed", "error": "secret"}))
            raise AssertionError("read beyond terminal failure")
        with self.assertRaisesRegex(EvidenceRagError, "^responses_sse_terminal_failure:failed$"):
            _sse.consume(source(), lambda: 0.0)

    def test_duplicate_failure_sequence_cannot_be_hidden(self):
        data = frame({"type": "response.created", "sequence_number": 1})
        data += frame({"type": "error", "sequence_number": 1,
                       "code": "insufficient_quota", "message": "private"})
        with self.assertRaisesRegex(EvidenceRagError, "^responses_sse_terminal_failure:quota$"):
            _sse.consume(io.BytesIO(data + completed()), lambda: 0.0)

    def test_duplicate_json_type_and_frame_budget_are_rejected(self):
        invalid = b'data: {"type":"error","type":"response.created"}\n\n'
        with self.assertRaisesRegex(EvidenceRagError, "invalid_json"):
            list(_sse.events(io.BytesIO(invalid)))
        for lines in ([b"data: " + b"x" * 10_000_001],
                      [b"data: " + b"x" * 5_000_000] * 2):
            with self.assertRaisesRegex(EvidenceRagError, "responses_sse_frame_limit"):
                list(_sse.events(iter(lines)))


if __name__ == "__main__":
    unittest.main()
