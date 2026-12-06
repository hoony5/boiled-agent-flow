"""Bounded SHA receipts for files physically owned by one Run artifact root."""
from __future__ import annotations

import os
import stat
from pathlib import Path

from .contracts import FlowError, sha
from .path_contract import is_link, safe_relative

MAX_BYTES = 10_000_000


def artifact_evidence(run: Path, relative: str) -> dict:
    return read_artifact(run, relative)[0]


def read_artifact(run: Path, relative: str) -> tuple[dict, bytes]:
    """Return the receipt and the exact bytes that were validated."""
    name = _relative(relative)
    root = _root(Path(run))
    target = _artifact_target(root, name)
    content = _bounded_content(target)
    _artifact_parts(root, name)
    return {"path": name.as_posix(), "size": len(content), "sha256": sha(content)}, content


def _relative(relative):
    if not isinstance(relative, str) or not relative or "\x00" in relative:
        raise FlowError("invalid_artifact_path")
    try:
        if any(part in {"", ".", ".."} for part in relative.split("/")):
            raise FlowError("unsafe_artifact_path")
        return safe_relative(relative)
    except FlowError as exc:
        raise FlowError("unsafe_artifact_path") from exc


def _root(run):
    base = run / "artifacts"
    if (is_link(run) or is_link(run.parent) or is_link(base)
            or not base.is_dir()):
        raise FlowError("unsafe_artifact_root")
    return base.resolve()


def _artifact_parts(root, name):
    for length in range(1, len(name.parts) + 1):
        if is_link(root / Path(*name.parts[:length])):
            raise FlowError("unsafe_artifact_path")


def _artifact_target(root, name):
    _artifact_parts(root, name)
    target = root / name
    if (not target.resolve().is_relative_to(root) or not target.is_file()):
        raise FlowError("artifact_must_be_local_file_inside_run_artifacts")
    return target


def _bounded_content(path):
    from .path_contract import _same_open_file
    observed = path.stat()
    with path.open("rb") as file:
        before = os.fstat(file.fileno())
        _ownership(before)
        if not _same_open_file(observed, before):
            raise FlowError("artifact_changed_during_read")
        data = file.read(MAX_BYTES + 1)
        _stable(before, os.fstat(file.fileno()), len(data))
    _verify_after_read(path, observed)
    return data


def _verify_after_read(path, observed):
    from .path_contract import _same_open_file
    if is_link(path) or not _same_open_file(observed, path.stat()):
        raise FlowError("artifact_changed_during_read")


def _ownership(info):
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
        raise FlowError("unsafe_artifact_path")
    if info.st_size > MAX_BYTES:
        raise FlowError("artifact_must_be_local_file_inside_run_artifacts")


def _stable(before, after, length):
    if (length > MAX_BYTES or length != before.st_size or
            before.st_size != after.st_size or
            before.st_mtime_ns != after.st_mtime_ns or after.st_nlink != 1):
        raise FlowError("artifact_changed_during_read")
