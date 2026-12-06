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
    if response.get("ok") is not True:
        raise EvidenceRagError(response.get("error", "native_evidence_error"))
    return response["result"]


def _invoke(library, payload):
    ptr = library.evidence_run(payload, len(payload))
    if not ptr:
        raise RuntimeError("native evidence returned null")
    try:
        return json.loads(ctypes.string_at(ptr))
    finally:
        library.evidence_free(ptr)
