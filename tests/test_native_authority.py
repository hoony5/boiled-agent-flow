"""Loopback-only checks of separate native authority routes."""
import json
import unittest
from evidence_rag import _authority, _http
from evidence_rag.errors import EvidenceRagError
from test_native_http import server, send, open_local

PATH = "/v1/auth/session/validate"
TOKEN = "synthetic-auth-key-123456"
COST_PATH = "/v1/organization/costs?bucket_width=1d&page=cursor%2B%3D"


def auth(host, *, pin=None, allowed=True):
    url = f"http://127.0.0.1:{host.server_port}{PATH}"
    return _authority.auth(url, pin or url, TOKEN, 3000, allow_loopback_http=allowed)


class AuthorityTests(unittest.TestCase):
    def test_admin_exact_read_only_route(self):
        with server(lambda h: send(h, b'{"amount":0.00000000000000000000000000000001}')) as host:
            with _authority.admin_fixture(COST_PATH, host.server_port, 3000) as r:
                self.assertIn(b"00000000000000000001", r.read())
        self._assert_admin(host.calls)

    def _assert_admin(self, calls):
        method, path, raw, headers = calls[0]
        self.assertEqual((method, path, raw), ("GET", COST_PATH, b""))
        self.assertEqual(headers["authorization"], "Bearer local-fixture-only")
        self.assertEqual(len(calls), 1)

    def test_admin_and_regular_routes_cannot_cross(self):
        with server(lambda h: send(h, b"{}")) as host:
            with self.assertRaisesRegex(EvidenceRagError, "invalid_admin_route"):
                _authority.admin_fixture("/v1/responses", host.server_port, 3000)
            with self.assertRaisesRegex(EvidenceRagError, "invalid_transport_route"):
                open_local(host, "GET", "/v1/organization/costs")
        self.assertEqual(host.calls, [])

    def test_auth_pin_and_http_gate_before_network(self):
        with server(lambda h: send(h, b"{}")) as host:
            with self.assertRaisesRegex(EvidenceRagError, "invalid_auth_authority_pin"):
                auth(host, pin="https://example.invalid" + PATH)
            with self.assertRaisesRegex(EvidenceRagError, "invalid_auth_authority_scheme"):
                auth(host, allowed=False)
        self.assertEqual(host.calls, [])

    def test_auth_no_store_and_exact_bearer(self):
        with server(lambda h: send(h, b"{}", headers=[("Content-Type", "application/json")])) as host:
            with auth(host) as reply:
                self.assertEqual(reply.read(), b"{}")
        self._assert_auth(host.calls)

    def _assert_auth(self, calls):
        method, path, raw, headers = calls[0]
        self.assertEqual((method, path, raw), ("GET", PATH, b""))
        self.assertEqual(headers["authorization"], "Bearer " + TOKEN)
        self.assertEqual(headers["cache-control"], "no-store")
        self.assertEqual(len(calls), 1)

    def test_authority_redirect_never_forwards_bearer(self):
        with server(lambda h: send(h, b"{}")) as target:
            self._redirect(target)
        self.assertEqual(target.calls, [])

    def _redirect(self, target):
        location = f"http://127.0.0.1:{target.server_port}{PATH}"
        with server(lambda h: send(h, b"", 307, [("Location", location)])) as host:
            with auth(host) as reply:
                self.assertEqual(reply.status, 307)
        self.assertEqual(len(host.calls), 1)

    def test_admin_query_injection_rejected_without_network(self):
        with server(lambda h: send(h, b"{}")) as host:
            for suffix in ("?other=1", "?page=a&page=b", "?page=%zz"):
                with self.assertRaisesRegex(EvidenceRagError, "invalid_admin_route"):
                    _authority.admin_fixture("/v1/organization/costs"+suffix, host.server_port, 3000)
        self.assertEqual(host.calls, [])

    def test_tls_fixture_cannot_expand_production_trust(self):
        for url in ("https://example.invalid:443" + PATH,
                    "https://localhost:4567" + PATH,
                    "https://127.0.0.1" + PATH,
                    "http://127.0.0.1:4567" + PATH):
            with self.assertRaisesRegex(EvidenceRagError, "invalid_auth_"):
                _authority.auth_tls_fixture(url, url, TOKEN, b"invalid", 100)
        url = "https://127.0.0.1:4567" + PATH
        with self.assertRaisesRegex(EvidenceRagError, "invalid_auth_authority_pin"):
            _authority.auth_tls_fixture(url, "https://example.invalid" + PATH,
                                        TOKEN, b"invalid", 100)
        for ca in (b"", b"x" * 16385):
            with self.assertRaisesRegex(EvidenceRagError, "invalid_auth_tls_fixture_ca"):
                _authority.auth_tls_fixture(url, url, TOKEN, ca, 100)
