"""Verify citation bytes against the pinned, unchanged original document."""
from __future__ import annotations

from pathlib import Path

from .errors import EvidenceRagError
from .utils import sha


def read_verified(source, digest, *, roots=()):
    path = Path(source)
    if not path.is_absolute() or not path.is_file() or path.is_symlink():
        raise EvidenceRagError("evidence_rag_source_missing_or_unsafe")
    _root_guard(path, roots)
    body = path.read_bytes()
    if sha(body) != digest:
        raise EvidenceRagError("skill_rag_source_sha_drift_reindex_required")
    return body


def _root_guard(path, roots):
    if not roots:
        return
    resolved = path.resolve()
    allowed = [Path(root).resolve() for root in roots]
    if not any(resolved.is_relative_to(root) for root in allowed):
        raise EvidenceRagError("evidence_rag_source_outside_allowed_roots")


def verify_chunk(hit, *, cache=None, roots=()):
    memory = cache if cache is not None else {}
    path = Path(hit["source_path"])
    original = _cached(path, hit["source_sha256"], memory, roots)
    content = original[hit["start_byte"]:hit["end_byte"]]
    if not _content_matches(hit, content):
        raise EvidenceRagError("skill_rag_chunk_source_mismatch")
    return hit


def _cached(path, digest, memory, roots):
    if path not in memory:
        memory[path] = read_verified(path, digest, roots=roots)
    else:
        _root_guard(path, roots)
    return memory[path]


def _content_matches(hit, content):
    return content == hit["content"].encode("utf-8") and sha(content) == hit["content_sha256"]
