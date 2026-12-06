"""Assemble source-verified context; keep nearby safety conditions with procedures."""
from __future__ import annotations

from pathlib import Path

from .diversify import order
from .errors import EvidenceRagError
from .fts import unpack
from .integrity import verify_chunk

MAX_CONTEXT_BYTES = 36_000


def assemble(conn, ranked, *, budget_bytes=16_000, decorate=None,
             allowed_roots=(), validate_source=None):
    _budget(budget_bytes)
    state = {"hits": [], "used": 0, "seen": set(), "cache": {}, "skipped": 0}
    for hit in order(ranked):
        _append(conn, hit, state, budget_bytes, decorate,
                allowed_roots, validate_source)
    return state


def _budget(value):
    if type(value) is not int or not 0 < value <= MAX_CONTEXT_BYTES:
        raise EvidenceRagError("skill_rag_context_budget_invalid")


def _append(conn, hit, state, budget, decorate, roots, validator):
    chosen = closure(conn, hit, state["seen"])
    cost = _size(chosen)
    if cost > budget - state["used"]:
        state["skipped"] += 1
        return
    _store(state, chosen, cost, decorate, roots, validator)


def _size(rows):
    return sum(len(row["content"].encode("utf-8")) + 250 for row in rows)


def _store(state, chosen, cost, decorate, roots, validator):
    verified = [_verified(row, state["cache"], roots, validator) for row in chosen]
    state["hits"].extend(decorate(row) if decorate else row for row in verified)
    state["seen"].update(row["chunk_id"] for row in chosen)
    state["used"] += cost


def _verified(hit, cache, roots, validator):
    if validator:
        validator(Path(hit["source_path"]), hit["kind"])
    return verify_chunk(hit, cache=cache, roots=roots)


def closure(conn, hit, already=()):
    if hit["chunk_id"] in already:
        return []
    if not _requires_guard(hit):
        return [hit]
    parent = nearest_guard(conn, hit)
    if parent is None or parent["chunk_id"] in already:
        return [hit]
    return [parent, hit]


def _requires_guard(hit):
    facets = set(hit["facets"])
    return bool({"procedure", "tool_command"} & facets and
                not {"constraint", "precondition"} & facets)


def nearest_guard(conn, hit):
    rows = conn.execute(_guard_sql(), (
        hit["source_id"], hit["chunk_id"], hit["start_line"])).fetchall()
    if not rows:
        return None
    return {**unpack({**dict(rows[0]), "rank": 0.0}),
            "retrieval_score": 0, "selection_reason": "same_source_guard"}


def _guard_sql():
    return ("SELECT c.*,s.skill_name,s.source_path,s.source_sha256,s.kind,s.description "
            "FROM source_chunks c JOIN source_documents s ON s.id=c.source_id "
            "WHERE c.source_id=? AND c.chunk_id<>? "
            "AND EXISTS (SELECT 1 FROM chunk_facets f WHERE f.chunk_id=c.chunk_id "
            "AND f.dimension IN ('constraint','precondition')) "
            "ORDER BY abs(c.start_line-?) LIMIT 1")
