"""Ephemeral, synthetic loopback TLS authority verification; never live credentials."""
from pathlib import Path
import shutil
import ssl
import subprocess
import tempfile
import unittest

from evidence_rag import _authority
from evidence_rag.errors import EvidenceRagError
from test_native_http import server, send


PATH = "/v1/auth/session/validate"
KEY = "synthetic-tls-fixture-key"


def openssl():
    executable = shutil.which("openssl")
    if executable:
        return executable
    git = shutil.which("git")
    if git:
        bundled = Path(git).resolve().parent.parent / "usr/bin/openssl.exe"
        if bundled.is_file():
            return str(bundled)
    return None


def certificates(executable, directory, *, san="IP:127.0.0.1"):
    def run(*args):
        subprocess.run([executable, *args], cwd=directory, check=True,
                       capture_output=True, timeout=20)

    run("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1",
        "-nodes", "-keyout", "ca-key.pem", "-out", "ca.pem", "-days", "1",
        "-subj", "/CN=Ephemeral test CA", "-addext", "basicConstraints=critical,CA:TRUE",
        "-addext", "keyUsage=critical,keyCertSign,cRLSign")
    run("req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1",
        "-nodes", "-keyout", "leaf-key.pem", "-out", "leaf.csr",
        "-subj", "/CN=Ephemeral test server")
    (directory / "leaf.ext").write_text(
        "basicConstraints=critical,CA:FALSE\n"
        "keyUsage=critical,digitalSignature\n"
        "extendedKeyUsage=serverAuth\n"
        f"subjectAltName={san}\n", encoding="ascii")
    run("x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca-key.pem",
        "-CAcreateserial", "-out", "leaf.pem", "-days", "1", "-extfile", "leaf.ext")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(directory / "leaf.pem", directory / "leaf-key.pem")
    return context, ssl.PEM_cert_to_DER_cert((directory / "ca.pem").read_text(encoding="ascii"))


class TlsAuthorityTests(unittest.TestCase):
    def test_fixture_ca_is_scoped_and_hostname_still_verified(self):
        executable = openssl()
        if executable is None:
            self.skipTest("OpenSSL CLI not available for ephemeral TLS fixtures")
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            context, ca = certificates(executable, root)
            with server(lambda h: send(h, b"{}"), tls_context=context) as host:
                url = f"https://127.0.0.1:{host.server_port}{PATH}"
                with _authority.auth_tls_fixture(url, url, KEY, ca, 3000) as reply:
                    self.assertEqual(reply.read(), b"{}")
                # The fixture's trust anchor must not enter production trust.
                with self.assertRaises(EvidenceRagError):
                    _authority.auth(url, url, KEY, 3000)
            self.assertEqual(len(host.calls), 1)
            method, path, raw, headers = host.calls[0]
            self.assertEqual((method, path, raw), ("GET", PATH, b""))
            self.assertEqual(headers["authorization"], "Bearer " + KEY)
            self.assertEqual(headers["cache-control"], "no-store")
            wrong = root / "wrong-san"
            wrong.mkdir()
            context, ca = certificates(executable, wrong, san="IP:127.0.0.2")
            with server(lambda h: send(h, b"{}"), tls_context=context) as host:
                url = f"https://127.0.0.1:{host.server_port}{PATH}"
                with self.assertRaises(EvidenceRagError):
                    _authority.auth_tls_fixture(url, url, KEY, ca, 3000)
            self.assertEqual(host.calls, [])
