"""Native lexical operations and the read-only SQL adapter for host ranking."""
from __future__ import annotations

import json
from .errors import EvidenceRagError
from ._native import call
from .facets import dimensions as known_dimensions

CANDIDATE_LIMIT = 256


def terms(query, *, aliases=(), stopwords=()):
    return call("terms", query=query, aliases=list(map(str, aliases)),
                stopwords=list(stopwords))


def candidates(conn, tokens, *, dimensions=(), owners=(), limit=CANDIDATE_LIMIT):
    if not tokens:
        return []
    dims = tuple(dict.fromkeys(dimensions))
    names = tuple(dict.fromkeys(owners))
    _arguments(dims, names, limit)
    match = _matcher(tokens)
    sql = _select_sql() + _facet_filter(dims) + _owner_filter(names)
    return conn.execute(sql + "ORDER BY rank LIMIT ?", (match, *dims, *names, limit)).fetchall()


def _matcher(tokens):
    return " OR ".join('"' + token.replace('"', '') + '"' for token in tokens)


def _arguments(dimensions, owners, limit):
    if (type(limit) is not int or not 1 <= limit <= 2000 or
            len(dimensions) > 48 or len(owners) > 2000):
        raise EvidenceRagError("evidence_rag_fts_budget_invalid")
    if not all(isinstance(item, str) and item for item in (*dimensions, *owners)):
        raise EvidenceRagError("evidence_rag_fts_filter_invalid")


def _select_sql():
    return ("SELECT c.*,s.skill_name,s.source_path,s.source_sha256,s.kind,"
            "s.description,bm25(chunk_fts,0,3,2,2,1,1) AS rank "
            "FROM chunk_fts JOIN source_chunks c ON c.chunk_id=chunk_fts.chunk_id "
            "JOIN source_documents s ON s.id=c.source_id WHERE chunk_fts MATCH ? ")


def _facet_filter(dimensions):
    if not dimensions:
        return ""
    marks = ",".join("?" * len(dimensions))
    return ("AND EXISTS (SELECT 1 FROM chunk_facets f WHERE f.chunk_id=c.chunk_id "
            "AND f.dimension IN (" + marks + ")) ")


def _owner_filter(names):
    if not names:
        return ""
    return "AND s.skill_name IN (" + ",".join("?" * len(names)) + ") "


def unpack(row):
    keys = ("chunk_id", "skill_name", "source_path", "source_sha256", "kind",
            "source_id", "content", "content_sha256", "start_byte", "end_byte",
            "start_line", "end_line", "start_char", "end_char", "description")
    return {**{name: row[name] for name in keys},
            "heading_path": json.loads(row["heading_path_json"]),
            "facets": _ordered_facets(row["facets_json"]), "fts_rank": row["rank"]}


def _ordered_facets(raw):
    value = json.loads(raw)
    return {**{k: value[k] for k in known_dimensions() if k in value}, **value}


def matched_terms(hit, tokens):
    return set(call("matched_terms", hit=hit, tokens=list(tokens)))


def word_present(term, content):
    return call("word_present", term=term, content=content)


def weighted_term(term, title, description, content):
    return call("weighted_term", term=term, title=title, description=description,
                content=content)
