"""Real loopback streaming transport, never a live provider."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import threading
import unittest

from evidence_rag import _http
from evidence_rag.errors import EvidenceRagError


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        self._receive()

    def do_POST(self):
        self._receive()

    def _receive(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.server.calls.append((self.command, self.path, body, dict(self.headers)))
        self.server.reply(self)

    def log_message(self, *args):
        pass


@contextmanager
def server(reply, *, tls_context=None):
    host = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    host.calls, host.reply = [], reply
    if tls_context is not None:
        try:
            host.socket = tls_context.wrap_socket(host.socket, server_side=True)
        except BaseException:
            host.server_close()
            raise
    thread = threading.Thread(target=host.serve_forever, kwargs={"poll_interval": .01})
    thread.start()
    try:
        yield host
    finally:
        host.shutdown()
        thread.join()
        host.server_close()


def send(handler, raw, status=200, headers=()):
    handler.send_response(status)
    handler.send_header("Content-Length", str(len(raw)))
    for k, v in headers:
        handler.send_header(k, v)
    handler.end_headers()
    try:
        handler.wfile.write(raw)
    except OSError:
        pass


def open_local(host, method, path, body=b"", **headers):
    meta = {"method": method, "path": path, **headers}
    return _http.fixture_response(meta, body, host.server_port, 3000)


class HttpStreamTests(unittest.TestCase):
    def test_input_token_count_route(self):
        body = b'{"model":"fixture","input":"text"}'
        with server(self._count_reply) as host:
            with open_local(host, "POST", "/v1/responses/input_tokens", body, content_type="application/json") as reply:
                self.assertEqual(reply.read(), b'{"object":"response.input_tokens","input_tokens":12}')
        self._assert_count_route(host.calls, body)

    def _count_reply(self, handler):
        send(handler, b'{"object":"response.input_tokens","input_tokens":12}')

    def _assert_count_route(self, calls, body):
        self.assertEqual([(row[0], row[1], row[2]) for row in calls],
                         [("POST", "/v1/responses/input_tokens", body)])

    def test_batch_routes_and_exact_multipart(self):
        body = b"fixture-upload\x00\xff"
        content_type = "multipart/form-data; boundary=agentflow" + "a"*32
        with server(lambda h: send(h, b'{"id":"file-ok"}')) as host:
            with open_local(host, "POST", "/v1/files", body, content_type=content_type) as r:
                self.assertEqual(r.read(), b'{"id":"file-ok"}')
        self._assert_upload(host.calls[0], body, content_type)

    def _assert_upload(self, row, body, media):
        method, path, actual, headers = row
        self.assertEqual((method, path, actual), ("POST", "/v1/files", body))
        self.assertEqual(headers["content-type"], media)
        self.assertEqual(headers["authorization"], "Bearer local-fixture-only")

    def test_download_is_chunked_and_byte_exact(self):
        raw = bytes(range(256)) * 8192
        with server(lambda h: send(h, raw)) as host:
            with open_local(host, "GET", "/v1/files/file-ok/content") as r:
                chunks = iter(lambda: r.read(65536), b"")
                self.assertEqual(b"".join(chunks), raw)
        self.assertEqual(len(host.calls), 1)

    def test_recovery_headers(self):
        with server(lambda h: send(h, b"{}", headers=[("x-request-id", "req-local")])) as host:
            with self._post(host) as response:
                self.assertEqual(response.headers.get("X-Request-ID"), "req-local")
            with open_local(host, "GET", "/v1/responses/resp_ok/input_items?order=desc&limit=1") as r:
                self.assertEqual(r.read(), b"{}")
        self.assertEqual([r[0] for r in host.calls], ["POST", "GET"])

    def _post(self, host):
        return open_local(host, "POST", "/v1/responses", b"{}", content_type="application/json",
                          client_id="af-"+"b"*32, accept="text/event-stream")

    def test_early_stream_observation_before_terminal(self):
        seen = threading.Event()
        with server(lambda h: self._stream(h, seen)) as host:
            with self._post(host) as r:
                self.assertEqual(r.readline(), b"data: created\n")
                self.assertEqual(r.readline(), b"\n")
                seen.set()
                self.assertEqual(r.read(), b"data: completed\n\n")
        self.assertTrue(seen.is_set())

    def _stream(self, h, seen):
        first, last = b"data: created\n\n", b"data: completed\n\n"
        h.send_response(200)
        h.send_header("Content-Length", str(len(first+last)))
        h.end_headers()
        h.wfile.write(first)
        h.wfile.flush()
        if seen.wait(1):
            h.wfile.write(last)

    def test_redirect_not_followed_and_status_visible(self):
        with server(lambda h: send(h, b"{}")) as target:
            location = f"http://127.0.0.1:{target.server_port}/v1/responses"
            with server(lambda h: send(h, b"", 307, [("Location", location)])) as host:
                with self._post(host) as r:
                    self.assertEqual(r.status, 307)
            self.assertEqual(len(host.calls), 1)
            self.assertEqual(target.calls, [])

    def test_invalid_route_rejected_before_network(self):
        with server(lambda h: send(h, b"{}")) as host:
            for path in ("/v1/files/../content", "/v1/batches?limit=99", "//host/v1/responses"):
                with self.assertRaisesRegex(EvidenceRagError, "invalid_transport_route"):
                    open_local(host, "GET", path)
        self.assertEqual(host.calls, [])

    def test_independent_stream_handles_and_close(self):
        with server(lambda h: send(h, b"abc\nxyz\n")) as host:
            a = open_local(host, "GET", "/v1/batches?limit=1")
            with a, open_local(host, "GET", "/v1/responses/resp_ok") as b:
                self.assertEqual(a.readline(), b"abc\n")
                self.assertEqual(b.read(), b"abc\nxyz\n")
                self.assertEqual(a.read(), b"xyz\n")
            with self.assertRaises(ValueError):
                a.read()
