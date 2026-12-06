"""Parameterized FTS5 retrieval; owner labels are adapter-neutral namespaces."""
from __future__ import annotations

import json
import re

from .errors import EvidenceRagError

TERM = re.compile(r"[a-z][a-z0-9_-]*|[가-힣]{2,}", re.IGNORECASE)
CANDIDATE_LIMIT = 256


def terms(query, *, aliases=(), stopwords=()):
    if not isinstance(query, str) or not 0 < len(query) <= 3000:
        raise EvidenceRagError("evidence_rag_query_missing_or_too_large")
    words = [match.group().lower() for match in TERM.finditer(query)]
    words.extend(str(term).lower() for term in aliases)
    ignored = set(stopwords)
    return list(dict.fromkeys(
        word for word in words if 2 <= len(word) <= 40 and word not in ignored
    ))[:32]


def candidates(conn, tokens, *, dimensions=(), owners=(), limit=CANDIDATE_LIMIT):
    if not tokens:
        return []
    dims = tuple(dict.fromkeys(dimensions))
    names = tuple(dict.fromkeys(owners))
    _arguments(dims, names, limit)
    match = _matcher(tokens)
    sql = _select_sql() + _facet_filter(dims) + _owner_filter(names)
    values = (match, *dims, *names, limit)
    return conn.execute(sql + "ORDER BY rank LIMIT ?", values).fetchall()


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
            "facets": json.loads(row["facets_json"]), "fts_rank": row["rank"]}


def matched_terms(hit, tokens):
    corpus = " ".join([hit["content"], hit["description"], hit["skill_name"],
                       *hit["heading_path"]]).lower()
    return {term for term in tokens if word_present(term, corpus)}


def word_present(term, content):
    return bool(re.search(r"(?<![a-z0-9])" + re.escape(term) +
                          r"(?![a-z0-9])", content))


def weighted_term(term, title, description, content):
    return (6 if word_present(term, title) else
            3 if word_present(term, description) else
            1 if word_present(term, content) else 0)
