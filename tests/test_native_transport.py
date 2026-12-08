"""Actual local HTTP/SSE ABI integration. No live endpoint or credential."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import threading
import time
import unittest

from evidence_rag import _transport
from evidence_rag.errors import EvidenceRagError


def frame(kind, **fields):
    return b"data: " + json.dumps({"type": kind, **fields}).encode("utf-8") + b"\n\n"


COMPLETE = frame("response.completed", response={"status": "completed", "id": "fixture"})
BODY = b'{"model":"fixture","stream":true}'


class _Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        self.server.requests.append((self.path, body, self.headers.get("Authorization")))
        self.server.responder(self)

    def log_message(self, *args):
        pass


@contextmanager
def server(responder):
    host = ThreadingHTTPServer(("127.0.0.1", 0), _Handler)
    host.requests = []
    host.responder = responder
    worker = threading.Thread(target=host.serve_forever, kwargs={"poll_interval": .01})
    worker.start()
    try:
        yield host
    finally:
        host.shutdown()
        worker.join()
        host.server_close()


def send(handler, status, body, media="text/event-stream", headers=()):
    handler.send_response(status)
    handler.send_header("Content-Type", media)
    handler.send_header("Content-Length", str(len(body)))
    for key, value in headers:
        handler.send_header(key, value)
    handler.end_headers()
    try:
        handler.wfile.write(body)
    except OSError:
        pass


def request(host, timeout=1000):
    return _transport.fixture(BODY, host.server_port, timeout)


class TransportTests(unittest.TestCase):
    def test_request_bytes_and_sse_receipt(self):
        delta = frame("response.output_text.delta", delta="private")
        with server(lambda h: send(h, 200, delta + COMPLETE)) as host:
            result, summary = request(host)
        self.assertEqual(host.requests, [("/v1/responses", BODY, "Bearer local-fixture-only")])
        self._assert_receipt(result, summary)

    def _assert_receipt(self, result, summary):
        self.assertEqual(result["id"], "fixture")
        self.assertEqual(summary["event_count"], 2)
        self.assertEqual(summary["delta_utf8_bytes"], 7)
        self.assertNotIn("private", json.dumps(summary))

    def test_no_redirect_or_retry(self):
        with server(lambda h: send(h, 200, COMPLETE)) as target:
            location = f"http://127.0.0.1:{target.server_port}/leak"
            with server(lambda h: send(h, 307, b"", headers=[("Location", location)])) as host:
                with self.assertRaisesRegex(EvidenceRagError, "http_307"):
                    request(host)
            self.assertEqual(len(host.requests), 1)
            self.assertEqual(target.requests, [])

    def test_http_failures_are_redacted(self):
        for status in (401, 429, 500):
            with self.subTest(status=status):
                with server(lambda h: send(h, status, b"secret", "application/json")) as host:
                    with self.assertRaisesRegex(EvidenceRagError, f"^queue_provider_responses_http_{status}$"):
                        request(host)
                self.assertEqual(len(host.requests), 1)

    def test_only_explicit_reasoning_rejection_is_classified(self):
        raw = b'{"error":{"param":"reasoning.effort","code":"unsupported_value","message":"private"}}'
        with server(lambda h: send(h, 400, raw, "application/json")) as host:
            with self.assertRaisesRegex(EvidenceRagError, "^queue_provider_responses_reasoning_effort_unsupported$"):
                request(host)
        self.assertEqual(len(host.requests), 1)

    def test_ambiguous_error_cannot_trigger_fallback(self):
        raw = b'{"error":{"param":"other","param":"reasoning.effort","code":"unsupported_value"}}'
        with server(lambda h: send(h, 400, raw, "application/json")) as host:
            with self.assertRaisesRegex(EvidenceRagError, "^queue_provider_responses_http_400$"):
                request(host)

    def test_wrong_content_type_and_truncated_frame(self):
        for raw, media, error in [(COMPLETE, "application/json", "sse_required"),
                                  (b"data: {", "text/event-stream", "truncated_frame")]:
            with self.subTest(error=error):
                with server(lambda h: send(h, 200, raw, media)) as host:
                    with self.assertRaisesRegex(EvidenceRagError, error):
                        request(host)

    def test_deadline_and_no_resend(self):
        def slow(handler):
            time.sleep(.4)
            send(handler, 200, COMPLETE)
        with server(slow) as host:
            with self.assertRaisesRegex(EvidenceRagError, "runtime_limit|transport_error"):
                request(host, 100)
        self.assertEqual(len(host.requests), 1)

    def test_disconnect_does_not_repeat_post(self):
        def close(handler):
            handler.close_connection = True
        with server(close) as host:
            with self.assertRaisesRegex(EvidenceRagError, "transport_error"):
                request(host)
        self.assertEqual(len(host.requests), 1)

    def test_fixture_validates_port_without_network(self):
        for port in (0, -1, 65536, True):
            with self.assertRaisesRegex(EvidenceRagError, "invalid_fixture_port"):
                _transport.fixture(BODY, port, 100)

    def test_overlong_physical_sse_line_is_rejected(self):
        raw = b"data: " + b"x" * 10_000_020 + b"\n\n"
        with server(lambda h: send(h, 200, raw)) as host:
            with self.assertRaisesRegex(EvidenceRagError, "responses_sse_frame_limit"):
                request(host, 5000)
        self.assertEqual(len(host.requests), 1)


if __name__ == "__main__":
    unittest.main()
