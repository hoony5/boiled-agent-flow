"""Native streaming HTTP reader for fixed-origin, explicitly authorized calls."""
import ctypes
from io import BufferedReader, RawIOBase
from email.message import Message
import json

from ._transport import _load, _body, _timeout
from .errors import EvidenceRagError


def _open_functions(lib):
    sig = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t]
    lib.transport_open.argtypes = sig + [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_uint64]
    lib.transport_open.restype = ctypes.c_void_p
    lib.transport_open_fixture.argtypes = sig + [ctypes.c_uint16, ctypes.c_uint64]
    lib.transport_open_fixture.restype = ctypes.c_void_p


def _read_functions(lib):
    lib.transport_read.argtypes = [ctypes.c_uint64, ctypes.c_void_p, ctypes.c_size_t]
    lib.transport_read.restype = ctypes.c_ssize_t
    lib.transport_close.argtypes = [ctypes.c_uint64]
    lib.transport_close.restype = ctypes.c_int32


def _reply(lib, ptr):
    if not ptr:
        raise EvidenceRagError("native_transport_null")
    try:
        envelope = json.loads(ctypes.string_at(ptr))
        if envelope.get("ok") is not True:
            raise EvidenceRagError(envelope.get("error", "native_transport_error"))
        return envelope["result"]
    finally:
        lib.transport_free(ptr)


class _Reader(RawIOBase):
    def __init__(self, lib, handle):
        super().__init__()
        self.lib = lib
        self.handle = handle

    def readable(self):
        return True

    def readinto(self, buffer):
        if self.closed:
            raise ValueError("I/O operation on closed transport")
        size = min(len(buffer), 65536)
        if not size:
            return 0
        target = (ctypes.c_ubyte * size).from_buffer(buffer)
        count = self.lib.transport_read(self.handle, target, size)
        if count < 0:
            raise OSError("native_transport_read_failed")
        return count

    def close(self):
        if not self.closed:
            self.lib.transport_close(self.handle)
        super().close()


def _response(lib, info):
    reader = _Reader(lib, info["handle"])
    try:
        response = BufferedReader(reader, buffer_size=65536)
        response.status = info["status"]
        response.headers = _headers(info)
        return response
    except BaseException:
        reader.close()
        raise


def _headers(info):
    headers = Message()
    for field, key in (("Content-Type", "content_type"), ("x-request-id", "request_id")):
        if info.get(key) is not None:
            headers[field] = info[key]
    return headers


def _prepare(metadata, body):
    lib = _load()
    _open_functions(lib)
    _read_functions(lib)
    raw = json.dumps(metadata, ensure_ascii=False, allow_nan=False).encode("utf-8")
    body = _body(body)
    return lib, raw, body


def open_response(metadata, body, key, timeout_ms):
    lib, raw, body = _prepare(metadata, body)
    secret = key.encode("utf-8")
    ptr = lib.transport_open(raw, len(raw), body, len(body), secret, len(secret), _timeout(timeout_ms))
    return _response(lib, _reply(lib, ptr))


def fixture_response(metadata, body, port, timeout_ms):
    if type(port) is not int or not 1 <= port <= 65535:
        raise EvidenceRagError("invalid_fixture_port")
    lib, raw, body = _prepare(metadata, body)
    ptr = lib.transport_open_fixture(raw, len(raw), body, len(body), port, _timeout(timeout_ms))
    return _response(lib, _reply(lib, ptr))
