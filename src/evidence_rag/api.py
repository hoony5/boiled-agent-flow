"""Public, installable RAG API for any local immutable Markdown corpus."""
from __future__ import annotations

from contextlib import closing
from pathlib import Path
from typing import Iterable

from . import fts
from .context import assemble
from .store import open_index, rebuild
from .errors import EvidenceRagError
from .integrity import read_verified


class EvidenceIndex:
    """A local derived index: all model/provider decisions remain external."""

    def __init__(self, database, *, allowed_roots=()):
        self.database = Path(database)
        self.allowed_roots = tuple(map(Path, allowed_roots))

    def rebuild(self, documents: Iterable[dict], *, references=()):
        records = list(documents)
        _check_documents(records, self.allowed_roots)
        resolver = (lambda path: references(path)) if callable(references) else None
        return rebuild(self.database, records, include_references=bool(resolver),
                       attachment_resolver=resolver)

    def search(self, question, *, owner_names=(), dimensions=(),
               budget_bytes=16_000, ignored_terms=(), aliases=()):
        tokens = fts.terms(question, aliases=aliases, stopwords=ignored_terms)
        if not tokens:
            return _empty(question, budget_bytes)
        with closing(open_index(self.database)) as conn:
            return _search(conn, tokens, question, owner_names, dimensions,
                           budget_bytes, self.allowed_roots)

    def verify_sources(self):
        with closing(open_index(self.database)) as conn:
            rows = conn.execute("SELECT source_path,source_sha256 FROM source_documents")
            return _verify_all(rows, self.allowed_roots)

    def info(self):
        with closing(open_index(self.database)) as conn:
            return {key: value for key, value in conn.execute(
                "SELECT name,value FROM index_metadata").fetchall()}


def _check_documents(records, roots):
    if len(records) > 50_000:
        raise EvidenceRagError("evidence_rag_source_count_limit")
    if not roots:
        return
    from .integrity import _root_guard
    for record in records:
        _root_guard(Path(record["path"]), roots)


def _search(conn, tokens, question, owners, facets, budget, roots):
    rows = fts.candidates(conn, tokens, owners=owners, dimensions=facets)
    ranked = [_rank(fts.unpack(row), tokens) for row in rows]
    ranked.sort(key=lambda row: (-row["retrieval_score"], row["chunk_id"]))
    state = assemble(conn, ranked, budget_bytes=budget, allowed_roots=roots)
    return _result(question, state, len(rows), budget)


def _rank(hit, tokens):
    present = fts.matched_terms(hit, tokens)
    title = (hit["skill_name"] + " " + " ".join(hit["heading_path"])).lower()
    description = hit["description"].lower()
    content = hit["content"].lower()
    score = sum(fts.weighted_term(t, title, description, content) for t in present)
    return {**hit, "retrieval_score": score, "matched_terms": sorted(present)}


def _result(question, state, candidates, budget):
    return {"schema_version": "evidence-rag-search.v1",
            "status": "retrieved_source_verified",
            "query": question, "hits": state["hits"],
            "selected_chunk_count": len(state["hits"]),
            "candidate_count": candidates, "used_bytes": state["used"],
            "budget_bytes": budget, "skipped_for_budget": state["skipped"],
            "model_calls": 0}


def _empty(question, budget):
    return {"schema_version": "evidence-rag-search.v1",
            "status": "retrieved_source_verified", "query": question, "hits": [],
            "selected_chunk_count": 0, "candidate_count": 0, "used_bytes": 0,
            "budget_bytes": budget, "skipped_for_budget": 0, "model_calls": 0}


def _verify_all(rows, roots):
    count = 0
    for path, checksum in rows:
        read_verified(Path(path), checksum, roots=roots)
        count += 1
    return {"status": "all_sources_sha_verified", "sources": count}
