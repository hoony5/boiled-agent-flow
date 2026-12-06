"""Explicit native HTTP boundary. No credentials in JSON, files or logs."""
from __future__ import annotations

import ctypes
from functools import lru_cache
import json
from pathlib import Path
import sys

from .errors import EvidenceRagError


def _library_path():
    name = ("boiled_transport.dll" if sys.platform == "win32" else
            "libboiled_transport.dylib" if sys.platform == "darwin" else
            "libboiled_transport.so")
    for root in Path(__file__).resolve().parents:
        crate = root / "native" / "transport"
        if (crate / "Cargo.toml").is_file():
            return crate / "target" / "release" / name
    raise RuntimeError("native transport checkout required")


@lru_cache(maxsize=1)
def _load():
    path = _library_path()
    if not path.is_file():
        raise RuntimeError("Rust transport missing; build native/transport with Cargo.lock")
    library = ctypes.CDLL(str(path.resolve(strict=True)))
    _bind(library)
    return library


def _bind(library):
    library.transport_abi_version.argtypes = []
    library.transport_abi_version.restype = ctypes.c_uint32
    if library.transport_abi_version() != 1:
        raise RuntimeError("unsupported native transport ABI")
    library.transport_free.argtypes = [ctypes.c_void_p]
    library.transport_free.restype = None
    _bind_requests(library)


def _bind_requests(library):
    library.transport_post.argtypes = [ctypes.c_char_p, ctypes.c_size_t,
                                      ctypes.c_char_p, ctypes.c_size_t, ctypes.c_uint64]
    library.transport_post.restype = ctypes.c_void_p
    _bind_fixtures(library)


def _bind_fixtures(library):
    library.transport_fixture.argtypes = [ctypes.c_char_p, ctypes.c_size_t,
                                         ctypes.c_uint16, ctypes.c_uint64]
    library.transport_fixture.restype = ctypes.c_void_p
    library.transport_fixture_tls.argtypes = library.transport_fixture.argtypes
    library.transport_fixture_tls.restype = ctypes.c_void_p


def _result(library, ptr):
    if not ptr:
        raise EvidenceRagError("native_transport_null")
    try:
        reply = json.loads(ctypes.string_at(ptr))
        if reply.get("ok") is not True:
            raise EvidenceRagError(reply.get("error", "native_transport_error"))
        value = reply["result"]
        return value["response"], value["summary"]
    finally:
        library.transport_free(ptr)


def _timeout(value):
    if type(value) is not int or not 0 <= value <= (1 << 64) - 1:
        raise EvidenceRagError("invalid_transport_timeout")
    return value


def _body(body):
    if not isinstance(body, bytes):
        raise EvidenceRagError("invalid_transport_body")
    return body


def post(body, key, timeout_ms):
    library = _load()
    body = _body(body)
    secret = key.encode("utf-8")
    ptr = library.transport_post(body, len(body), secret, len(secret), _timeout(timeout_ms))
    return _result(library, ptr)


def fixture(body, port, timeout_ms, *, tls=False):
    if type(port) is not int or not 1 <= port <= 65535:
        raise EvidenceRagError("invalid_fixture_port")
    library = _load()
    body = _body(body)
    fn = library.transport_fixture_tls if tls else library.transport_fixture
    return _result(library, fn(body, len(body), port, _timeout(timeout_ms)))
