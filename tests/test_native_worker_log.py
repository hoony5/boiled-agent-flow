"""Real ABI tests; the native library never launches a worker."""
import hashlib
import json
import unittest
from evidence_rag._native import worker_log


class WorkerLogAbiTests(unittest.TestCase):
    def test_receipt_preserves_raw_bytes_and_redacts_text(self):
        raw = b'invalid\x00\xff\r\n{"type":"turn.completed","usage":{"input_tokens":2}}\n'
        result = worker_log(raw)
        self.assertEqual(result["worker_log_sha256_at_exit"], hashlib.sha256(raw).hexdigest())
        self.assertEqual(result["usage"]["input_tokens"], 2)
        self.assertNotIn("invalid", json.dumps(result))

    def test_missing_usage_is_not_zero(self):
        result = worker_log(b'{"type":"turn.completed"}\n')
        self.assertEqual(result["usage"], {"observed": False, "basis": "invalid_provider_usage"})

    def test_no_json_transport_required_for_large_raw_log(self):
        raw = b'{"type":"item.completed","item":{"text":"' + b'x'*2_000_000 + b'"}}\n'
        result = worker_log(raw)
        self.assertEqual(result["provider_tool_error_count"], 0)
        self.assertEqual(result["worker_log_sha256_at_exit"], hashlib.sha256(raw).hexdigest())
        self.assertFalse(result["usage"]["observed"])
