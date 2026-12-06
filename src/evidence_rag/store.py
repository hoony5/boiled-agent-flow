"""Domain-neutral, versioned SQLite FTS5 index with legacy V1 SQL layout.

The physical `skill_name` column is a V1 owner/namespace label retained for
compatibility; the public API calls it a document namespace.
"""
from __future__ import annotations

import json
from pathlib import Path
import sqlite3
import uuid

from .errors import EvidenceRagError as FlowError
from .utils import canonical, sha
from .markdown import VERSION as CHUNK_VERSION, parse
from .facets import VERSION as FACET_VERSION

VERSION = "agent-flow-skill-rag-store.v1"
SCHEMA = Path(__file__).resolve().parent / "schemas/skill-capability-rag.v1.sql"


def rebuild(db, entries, *, include_references=False, attachment_resolver=None):
    supplied = Path(db)
    if supplied.is_symlink() or supplied.parent.is_symlink():
        raise FlowError("skill_rag_database_path_unsafe")
    target = supplied.resolve()
    target.parent.mkdir(parents=True, exist_ok=True)
    return _swap(target, entries, include_references, attachment_resolver)


def _swap(target, entries, references, attachment_resolver):
    candidate = target.with_name(target.name + ".build-" + uuid.uuid4().hex)
    try:
        report = _create(candidate, entries, references, attachment_resolver)
        candidate.replace(target)
        return {**report, "database": str(target)}
    finally:
        candidate.unlink(missing_ok=True)


def _create(path, entries, refs, attachment_resolver):
    conn = sqlite3.connect(str(path))
    try:
        conn.executescript(SCHEMA.read_text(encoding="utf-8"))
        stats = _ingest(conn, entries, refs, attachment_resolver)
        _metadata(conn, stats)
        conn.commit()
        _check(conn)
        return {"status": "rebuilt", **stats}
    finally:
        conn.close()


def _ingest(conn, entries, refs, attachment_resolver):
    stats = {"skills": 0, "sources": 0, "chunks": 0, "facets": 0,
             "relations": 0, "skipped_references": 0}
    for entry in entries:
        parsed = parse(entry["path"], expected_sha=entry.get("sha256"))
        _insert_source(conn, parsed, entry["name"], "skill", stats)
        stats["skills"] += 1
        if refs:
            _references(conn, entry, stats, attachment_resolver)
    return stats


def _references(conn, meta, stats, attachment_resolver):
    if attachment_resolver is None:
        raise FlowError("evidence_rag_attachment_resolver_required")
    files = _resolve_references(meta, attachment_resolver, stats)
    for path in files:
        _reference_scope(path, Path(meta["path"]).parent)
        if path.suffix.lower() in _text_types():
            _reference_source(conn, path, meta["name"], stats)


def _resolve_references(meta, resolver, stats):
    try:
        files = [Path(path) for path in resolver(Path(meta["path"]))]
        if files and Path(files[0]) == Path(meta["path"]):
            files = files[1:]
    except (FlowError, OSError):
        stats["skipped_references"] += 1
        return []
    return files


def _reference_scope(path, root):
    if path.is_symlink() or not path.resolve().is_relative_to(root.resolve()):
        raise FlowError("evidence_rag_reference_outside_source_tree")


def _text_types():
    return {".md", ".txt", ".py", ".json", ".yaml", ".yml",
            ".sh", ".ps1", ".toml", ".dart"}


def _reference_source(conn, path, owner, stats):
    from .markdown import MAX_SOURCE_BYTES
    if path.is_symlink() or path.stat().st_size > MAX_SOURCE_BYTES:
        stats["skipped_references"] += 1
        return
    try:
        parsed = parse(path)
    except (FlowError, OSError, UnicodeDecodeError):
        stats["skipped_references"] += 1
        return
    kind = _reference_kind(path)
    _insert_source(conn, parsed, owner, kind, stats)


def _reference_kind(path):
    return "script" if path.suffix.lower() in {".py", ".sh", ".ps1", ".dart"} else "reference"


def _insert_source(conn, parsed, owner, kind, stats):
    cursor = conn.execute(_source_sql(), _source_values(parsed, owner, kind))
    stats["sources"] += 1
    last, headings = None, {}
    for ordinal, chunk in enumerate(parsed["chunks"]):
        _insert_chunk(conn, cursor.lastrowid, owner, parsed, chunk, ordinal, stats)
        last = _relations(conn, chunk, last, headings, stats)


def _source_sql():
    return ("INSERT INTO source_documents (skill_name,source_path,kind,source_sha256,"
            "source_bytes,description,description_origin,metadata_json) VALUES (?,?,?,?,?,?,?,?)")


def _source_values(parsed, owner, kind):
    return (owner, parsed["path"], kind, parsed["source_sha256"],
            parsed["source_bytes"], parsed["description"],
            parsed["description_origin"], json.dumps(parsed["metadata"], ensure_ascii=False))


def _insert_chunk(conn, source_id, owner, parsed, chunk, ordinal, stats):
    fields = _chunk_values(source_id, chunk, ordinal)
    conn.execute(_chunk_sql(), fields)
    _insert_fts(conn, chunk, owner, parsed)
    _insert_facets(conn, chunk, stats)
    stats["chunks"] += 1


def _chunk_sql():
    columns = ("chunk_id,source_id,ordinal,heading_path_json,start_line,end_line,"
               "start_char,end_char,start_byte,end_byte,content_sha256,content,facets_json")
    return "INSERT INTO source_chunks(" + columns + ") VALUES (" + ",".join("?" * 13) + ")"


def _chunk_values(source_id, chunk, ordinal):
    range_fields = ("start_line", "end_line", "start_char", "end_char", "start_byte", "end_byte")
    return (chunk["chunk_id"], source_id, ordinal,
            json.dumps(chunk["heading_path"], ensure_ascii=False),
            *(chunk[key] for key in range_fields), chunk["content_sha256"],
            chunk["content"], json.dumps(chunk["facets"], ensure_ascii=False))


def _insert_fts(conn, chunk, owner, parsed):
    facets = " ".join(chunk["facets"])
    conn.execute("INSERT INTO chunk_fts VALUES (?,?,?,?,?,?)",
                 (chunk["chunk_id"], owner, parsed["description"],
                  " / ".join(chunk["heading_path"]), facets, chunk["content"]))


def _insert_facets(conn, chunk, stats):
    for name, evidence in chunk["facets"].items():
        conn.execute("INSERT INTO chunk_facets VALUES (?,?,?)",
                     (chunk["chunk_id"], name, json.dumps(evidence, ensure_ascii=False)))
        stats["facets"] += 1


def _relations(conn, chunk, previous, headings, stats):
    if previous:
        _edge(conn, previous, "next_section", chunk["chunk_id"], None, stats)
    ancestry = chunk["heading_path"]
    parent = headings.get(tuple(ancestry[:-1])) if len(ancestry) > 1 else None
    if parent:
        _edge(conn, chunk["chunk_id"], "parent_section", parent, None, stats)
    headings.setdefault(tuple(ancestry), chunk["chunk_id"])
    _declared_paths(conn, chunk, stats)
    return chunk["chunk_id"]


def _declared_paths(conn, chunk, stats):
    from .references import REFERENCE_PATTERN, safe_reference
    for value in set(REFERENCE_PATTERN.findall(chunk["content"])):
        try:
            ref = safe_reference(value.rstrip(".,;:"))
        except FlowError:
            continue
        _edge(conn, chunk["chunk_id"], "declared_reference", None, ref.as_posix(), stats)


def _edge(conn, origin, relation, target, path, stats):
    conn.execute("INSERT OR IGNORE INTO chunk_relations VALUES (?,?,?,?,?)",
                 (origin, relation, target, path, "observed_source_structure"))
    stats["relations"] += 1


def _metadata(conn, stats):
    values = {"store_version": VERSION, "chunk_version": CHUNK_VERSION,
              "facet_version": FACET_VERSION, "schema_sha256": sha(SCHEMA.read_bytes()),
              "build_stats": json.dumps(stats, sort_keys=True)}
    conn.executemany("INSERT INTO index_metadata VALUES (?,?)", values.items())


def _check(conn):
    if conn.execute("PRAGMA quick_check").fetchone()[0] != "ok":
        raise FlowError("skill_rag_sqlite_corrupt")
    if conn.execute("PRAGMA foreign_key_check").fetchall():
        raise FlowError("skill_rag_foreign_key_invalid")


def open_index(path):
    target = Path(path)
    if target.is_symlink() or not target.is_file():
        raise FlowError("skill_rag_index_missing_or_unsafe")
    conn = sqlite3.connect("file:" + target.resolve().as_posix() + "?mode=ro", uri=True)
    conn.row_factory = sqlite3.Row
    if not _version_ok(conn):
        conn.close()
        raise FlowError("skill_rag_index_version_mismatch")
    return conn


def _version_ok(conn):
    value = conn.execute("SELECT value FROM index_metadata WHERE name='store_version'").fetchone()
    return bool(value and value[0] == VERSION)
