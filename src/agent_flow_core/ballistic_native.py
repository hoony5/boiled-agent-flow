"""Thin ctypes transport to the Rust Ballistic core. No Python fallback."""
from __future__ import annotations

import ctypes
from functools import lru_cache
import json
import os
from pathlib import Path
import sys


def _library_name():
    if sys.platform == "win32":
        return "boiled_ballistic_core.dll"
    if sys.platform == "darwin":
        return "libboiled_ballistic_core.dylib"
    return "libboiled_ballistic_core.so"


def _library_path():
    configured = os.environ.get("BOILED_BALLISTIC_LIBRARY")
    if configured:
        path = Path(configured)
        if not path.is_absolute():
            raise RuntimeError("BOILED_BALLISTIC_LIBRARY must be absolute")
        return path
    return _checkout_library()


def _checkout_library():
    for root in Path(__file__).resolve().parents:
        crate = root / "native" / "ballistic"
        if (crate / "Cargo.toml").is_file():
            return crate / "target" / "release" / _library_name()
    raise RuntimeError("Rust Ballistic library not configured; build from checkout")


@lru_cache(maxsize=1)
def _load():
    path = _library_path()
    if not path.is_file():
        raise RuntimeError("Rust Ballistic library missing; cargo build --release --locked")
    library = ctypes.CDLL(str(path.resolve(strict=True)))
    library.ballistic_abi_version.argtypes = []
    library.ballistic_abi_version.restype = ctypes.c_uint32
    if library.ballistic_abi_version() != 1:
        raise RuntimeError("unsupported Ballistic ABI")
    _bind(library)
    return library


def _bind(library):
    library.ballistic_run.argtypes = [ctypes.c_char_p, ctypes.c_size_t]
    library.ballistic_run.restype = ctypes.c_void_p
    library.ballistic_free.argtypes = [ctypes.c_void_p]
    library.ballistic_free.restype = None


def call(op, **fields):
    library = _load()
    payload = json.dumps({"op": op, **fields}, separators=(",", ":"),
                         ensure_ascii=True, allow_nan=False).encode("utf-8")
    response = _invoke(library, payload)
    if response.get("ok") is not True:
        raise ValueError(response.get("error", "native_ballistic_error"))
    return response["result"]


def _invoke(library, payload):
    ptr = library.ballistic_run(payload, len(payload))
    if not ptr:
        raise RuntimeError("native Ballistic returned null")
    try:
        return json.loads(ctypes.string_at(ptr))
    finally:
        library.ballistic_free(ptr)
