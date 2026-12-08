"""Separate read-only admin and AuthServer transport boundaries."""
import ctypes

from ._http import _read_functions, _reply, _response
from ._transport import _load, _timeout
from .errors import EvidenceRagError

_SPAN = [ctypes.c_char_p, ctypes.c_size_t]


def _bind(lib, name, args):
    fn = getattr(lib, name)
    fn.argtypes = args
    fn.restype = ctypes.c_void_p
    return fn


def _invoke(name, signature, *args):
    lib = _load()
    _read_functions(lib)
    fn = _bind(lib, name, signature)
    return _response(lib, _reply(lib, fn(*args)))


def admin(path, key, timeout_ms):
    p, secret = path.encode("ascii"), key.encode("ascii")
    return _invoke("transport_admin_open", _SPAN * 2 + [ctypes.c_uint64],
                   p, len(p), secret, len(secret), _timeout(timeout_ms))


def admin_fixture(path, port, timeout_ms):
    if type(port) is not int or not 1 <= port <= 65535:
        raise EvidenceRagError("invalid_fixture_port")
    p = path.encode("ascii")
    return _invoke("transport_admin_fixture", _SPAN + [ctypes.c_uint16, ctypes.c_uint64],
                   p, len(p), port, _timeout(timeout_ms))


def auth(url, pin, key, timeout_ms, *, allow_loopback_http=False):
    if type(allow_loopback_http) is not bool:
        raise EvidenceRagError("invalid_auth_fixture_flag")
    u, p, secret = (s.encode("ascii") for s in (url, pin, key))
    args = (u, len(u), p, len(p), secret, len(secret), _timeout(timeout_ms), allow_loopback_http)
    return _invoke("transport_auth_open", _SPAN * 3 + [ctypes.c_uint64, ctypes.c_uint8], *args)


def auth_tls_fixture(url, pin, key, ca_der, timeout_ms):
    if type(ca_der) is not bytes or not 0 < len(ca_der) <= 16384:
        raise EvidenceRagError("invalid_auth_tls_fixture_ca")
    u, p, secret = (s.encode("ascii") for s in (url, pin, key))
    return _invoke("transport_auth_tls_fixture", _SPAN * 4 + [ctypes.c_uint64],
                   u, len(u), p, len(p), secret, len(secret), ca_der, len(ca_der),
                   _timeout(timeout_ms))
