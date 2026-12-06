"""Synchronous, borrowed-line SSE ABI. The host owns I/O and timing."""
from __future__ import annotations

import ctypes
import json
from ._native import _load, _result
from .errors import EvidenceRagError

_READ = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.POINTER(ctypes.c_size_t))
_CLOCK = ctypes.CFUNCTYPE(ctypes.c_double)


class _Source:
    def __init__(self, stream):
        self.iterator = iter(stream)
        self.current = None
        self.error = None

    def read(self, length):
        try:
            return self._borrow(next(self.iterator), length)
        except StopIteration:
            length[0] = 0
            return None
        except BaseException as exc:
            self.error = exc
            length[0] = 1
            return None

    def _borrow(self, line, length):
        self.current = line
        if not isinstance(line, bytes):
            raise EvidenceRagError("responses_sse_bytes_required")
        length[0] = len(line)
        return ctypes.cast(ctypes.c_char_p(line), ctypes.c_void_p).value

    def checked(self, library, pointer):
        if not pointer:
            raise RuntimeError("native SSE returned null")
        try:
            if self.error is not None:
                raise self.error
            return _result(json.loads(ctypes.string_at(pointer)))
        finally:
            library.evidence_free(pointer)


class _Timer:
    def __init__(self, clock, source):
        self.clock = clock
        self.began = clock()
        self.source = source

    def elapsed(self):
        try:
            return self.clock() - self.began
        except BaseException as exc:
            self.source.error = exc
            return float("nan")


def _bind_next(library):
    fn = library.evidence_sse_next
    fn.argtypes = [_READ]
    fn.restype = ctypes.c_void_p
    return fn


def _bind_consume(library):
    fn = library.evidence_sse_consume
    fn.argtypes = [_READ, _CLOCK]
    fn.restype = ctypes.c_void_p
    return fn


def events(stream):
    library = _load()
    source = _Source(stream)
    callback = _READ(source.read)
    fn = _bind_next(library)
    while True:
        item = source.checked(library, fn(callback))
        if item is None:
            return
        yield item


def consume(stream, clock):
    library = _load()
    source = _Source(stream)
    timer = _Timer(clock, source)
    fn = _bind_consume(library)
    result = source.checked(library, fn(_READ(source.read), _CLOCK(timer.elapsed)))
    return result["response"], result["summary"]
