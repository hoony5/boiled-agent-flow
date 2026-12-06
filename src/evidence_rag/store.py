"""Native ingestion; read-only SQL connection adapter for host-specific ranking."""
from pathlib import Path
import sqlite3

from ._native import call
from .errors import EvidenceRagError
from .integrity import _root_guard

VERSION = "agent-flow-skill-rag-store.v1"
SCHEMA = Path(__file__).resolve().parent / "schemas/skill-capability-rag.v1.sql"


def rebuild(db, entries, *, include_references=False, attachment_resolver=None,
            allowed_roots=()):
    records = list(entries)
    if len(records) > 50_000:
        raise EvidenceRagError("evidence_rag_source_count_limit")
    prepared = [_record(row, include_references, attachment_resolver, allowed_roots)
                for row in records]
    return call("rag_build", db=str(db), entries=prepared,
                roots=list(map(str, allowed_roots)))


def _record(row, refs, resolver, roots):
    path = Path(row["path"])
    _root_guard(path, roots)
    result = {"name": row["name"], "path": str(path), "sha256": row.get("sha256")}
    if refs:
        files, skipped = _attachments(path, resolver)
        result.update(references=list(map(str, files)), skipped_references=skipped)
    return result


def _attachments(path, resolver):
    if resolver is None:
        raise EvidenceRagError("evidence_rag_attachment_resolver_required")
    try:
        files = list(map(Path, resolver(path)))
    except (EvidenceRagError, OSError):
        return [], 1
    return (files[1:] if files and files[0] == path else files), 0


def open_index(path):
    target = Path(path)
    if target.is_symlink() or not target.is_file():
        raise EvidenceRagError("skill_rag_index_missing_or_unsafe")
    conn = sqlite3.connect(target.resolve().as_uri() + "?mode=ro", uri=True)
    conn.row_factory = sqlite3.Row
    if not _version_ok(conn):
        conn.close()
        raise EvidenceRagError("skill_rag_index_version_mismatch")
    return conn


def _version_ok(conn):
    value = conn.execute("SELECT value FROM index_metadata WHERE name='store_version'").fetchone()
    return bool(value and value[0] == VERSION)
