"""Thin native ABI transport. No interpreter fallback for evidence computation."""
from __future__ import annotations

import ctypes
from functools import lru_cache
import json
import os
from pathlib import Path
import sys

from .errors import EvidenceRagError


def _library_name():
    if sys.platform == "win32":
        return "boiled_evidence_core.dll"
    if sys.platform == "darwin":
        return "libboiled_evidence_core.dylib"
    return "libboiled_evidence_core.so"


def _library_path():
    configured = os.environ.get("BOILED_EVIDENCE_LIBRARY")
    if configured:
        path = Path(configured)
        if not path.is_absolute():
            raise RuntimeError("BOILED_EVIDENCE_LIBRARY must be absolute")
        return path
    return _checkout_library()


def _checkout_library():
    for root in Path(__file__).resolve().parents:
        crate = root / "native" / "evidence"
        if (crate / "Cargo.toml").is_file():
            return crate / "target" / "release" / _library_name()
    raise RuntimeError("Rust evidence library not configured; build from checkout")


@lru_cache(maxsize=1)
def _load():
    path = _library_path()
    if not path.is_file():
        raise RuntimeError("Rust evidence library missing; cargo build --release --locked")
    library = ctypes.CDLL(str(path.resolve(strict=True)))
    library.evidence_abi_version.argtypes = []
    library.evidence_abi_version.restype = ctypes.c_uint32
    if library.evidence_abi_version() != 1:
        raise RuntimeError("unsupported evidence ABI")
    _bind(library)
    return library


def _bind(library):
    library.evidence_run.argtypes = [ctypes.c_char_p, ctypes.c_size_t]
    library.evidence_run.restype = ctypes.c_void_p
    library.evidence_free.argtypes = [ctypes.c_void_p]
    library.evidence_free.restype = None


def call(op, **fields):
    library = _load()
    payload = json.dumps({"op": op, **fields}, separators=(",", ":"),
                         ensure_ascii=True, allow_nan=False).encode("utf-8")
    response = _invoke(library, payload)
    return _result(response)


def _result(response):
    if response.get("ok") is not True:
        raise EvidenceRagError(response.get("error", "native_evidence_error"))
    return response["result"]


def _invoke(library, payload, function=None):
    ptr = (function or library.evidence_run)(payload, len(payload))
    if not ptr:
        raise RuntimeError("native evidence returned null")
    try:
        return json.loads(ctypes.string_at(ptr))
    finally:
        library.evidence_free(ptr)


def fold_journal(seq, previous, has_state, records):
    library = _load()
    function = library.evidence_journal_fold
    function.argtypes = [ctypes.c_char_p, ctypes.c_size_t]
    function.restype = ctypes.c_void_p
    payload = _journal_payload(seq, previous, has_state, records)
    return _result(_invoke(library, payload, function))


def _journal_payload(seq, previous, has_state, records):
    header = json.dumps({"seq": seq, "previous": previous, "has_state": has_state},
                        separators=(",", ":")).encode("utf-8")
    rows = b",".join(_journal_record(raw, digest) for raw, digest in records)
    return header[:-1] + b',"records":[' + rows + b']}'


def _journal_record(raw, digest):
    pin = json.dumps(digest, ensure_ascii=True).encode("ascii")
    return b'{"canonical":' + raw + b',"digest":' + pin + b'}'


def lock_request(**fields):
    library = _load()
    fn = library.evidence_lock_request
    fn.argtypes = [ctypes.c_char_p, ctypes.c_size_t]
    fn.restype = ctypes.c_void_p
    payload = json.dumps(fields, ensure_ascii=True, separators=(",", ":")).encode("utf-8")
    return _result(_invoke(library, payload, fn))


def worker_log(raw):
    if not isinstance(raw, bytes):
        raise EvidenceRagError("invalid_worker_log_bytes")
    library = _load()
    fn = library.evidence_worker_log
    fn.argtypes = [ctypes.c_char_p, ctypes.c_size_t]
    fn.restype = ctypes.c_void_p
    return _result(_invoke(library, raw, fn))


def read_owned(path, maximum, *, strict_json=False):
    return _invoke_read(_owned_read_request(path, maximum, strict_json))


def read_artifact_snapshot(run, relative, *, strict_json=False, expected=None):
    request = {"run": str(run), "relative": relative}
    if strict_json:
        request["strict_json"] = True
    if expected is not None:
        request["expected"] = expected
    return _invoke_read(json.dumps(request, allow_nan=False).encode("utf-8"),
                        artifact=True)


def _invoke_read(payload, *, artifact=False):
    library = _load()
    fn = library.evidence_owned_read
    fn.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.POINTER(ctypes.c_size_t)]
    fn.restype = ctypes.c_void_p
    size = ctypes.c_size_t()
    ptr = fn(payload, len(payload), ctypes.byref(size))
    return _read_buffer(library, ptr, size.value, artifact=artifact)


def _owned_read_request(path, maximum, strict_json):
    request = {"path": str(path), "maximum": maximum}
    if strict_json:
        request["strict_json"] = True
    return json.dumps(request).encode("utf-8")


def _read_buffer(library, ptr, size, *, artifact=False):
    if not ptr or size < 1:
        raise RuntimeError("invalid native owned-read buffer")
    free = library.evidence_buffer_free
    free.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
    free.restype = None
    try:
        if ctypes.c_ubyte.from_address(ptr).value != 0:
            raise EvidenceRagError(ctypes.string_at(ptr + 1, size - 1).decode("utf-8"))
        if artifact:
            if size < 65:
                raise EvidenceRagError("invalid_artifact_snapshot")
            digest = ctypes.string_at(ptr + 1, 64)
            if any(c not in b"0123456789abcdef" for c in digest):
                raise EvidenceRagError("invalid_artifact_snapshot")
            return digest.decode("ascii"), ctypes.string_at(ptr + 65, size - 65)
        return ctypes.string_at(ptr + 1, size - 1)
    finally:
        free(ptr, size)
