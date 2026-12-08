"""Explicit Windows process-control ABI; callers own approval and receipts."""
import ctypes
from functools import lru_cache
import json
from pathlib import Path
import sys

from .errors import EvidenceRagError


def _path():
    if sys.platform != "win32":
        raise EvidenceRagError("relay_job_guard_windows_only")
    for root in Path(__file__).resolve().parents:
        crate = root / "native" / "process"
        if (crate / "Cargo.toml").is_file():
            return crate / "target" / "release" / "boiled_process.dll"
    raise EvidenceRagError("native_process_checkout_required")


@lru_cache(maxsize=1)
def _load():
    path = _path()
    if not path.is_file():
        raise EvidenceRagError("native_process_build_required")
    library = ctypes.CDLL(str(path.resolve(strict=True)))
    library.process_abi_version.argtypes = []
    library.process_abi_version.restype = ctypes.c_uint32
    if library.process_abi_version() != 1:
        raise EvidenceRagError("native_process_abi_mismatch")
    _bind(library)
    return library


def _bind(library):
    library.process_request.argtypes = [ctypes.c_char_p, ctypes.c_size_t]
    library.process_request.restype = ctypes.c_void_p
    library.process_free.argtypes = [ctypes.c_void_p]
    library.process_free.restype = None


def request(op, **fields):
    library = _load()
    raw = json.dumps({"op": op, **fields}, ensure_ascii=True, allow_nan=False).encode("utf-8")
    pointer = library.process_request(raw, len(raw))
    return _reply(library, pointer)


def _reply(library, pointer):
    if not pointer:
        raise EvidenceRagError("native_process_null")
    try:
        reply = json.loads(ctypes.string_at(pointer))
        if reply.get("ok") is not True:
            raise EvidenceRagError(reply.get("error", "native_process_failed"))
        return reply["result"]
    finally:
        library.process_free(pointer)
