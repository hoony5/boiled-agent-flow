"""Build/search/verify a local immutable corpus without LLM or network calls."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import sys

from . import sha
from .api import EvidenceIndex
from .errors import EvidenceRagError


def _parser(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("build", "search", "verify", "info"))
    parser.add_argument("--db", type=Path, required=True)
    _source_options(parser)
    _query_options(parser)
    return parser.parse_args(argv)


def _source_options(parser):
    parser.add_argument("--source", type=Path, action="append", default=[])
    parser.add_argument("--root", type=Path, action="append", default=[])


def _query_options(parser):
    parser.add_argument("--query")
    parser.add_argument("--budget-bytes", type=int, default=16_000)
    parser.add_argument("--owner", action="append", default=[])
    parser.add_argument("--dimension", action="append", default=[])
    parser.add_argument("--full-content", action="store_true")


def _run(args):
    index = EvidenceIndex(args.db, allowed_roots=args.root)
    if args.action == "build":
        return index.rebuild(_entries(args.source))
    if args.action == "verify":
        return index.verify_sources()
    if args.action == "info":
        return index.info()
    return _search(index, args)


def _entries(paths):
    if not paths:
        raise EvidenceRagError("evidence_rag_sources_required")
    rows = []
    for path in paths:
        rows.append(_entry(path))
    return rows


def _entry(path):
    if not path.is_file() or path.is_symlink():
        raise EvidenceRagError("evidence_rag_source_missing_or_unsafe")
    return {"name": path.parent.name or path.stem,
            "path": str(path.resolve()), "sha256": sha(path.read_bytes())}


def _search(index, args):
    if not args.query:
        raise EvidenceRagError("evidence_rag_query_required")
    result = index.search(args.query, owner_names=args.owner,
                          dimensions=args.dimension,
                          budget_bytes=args.budget_bytes)
    if not args.full_content:
        result["hits"] = [_brief(row) for row in result["hits"]]
    return result


def _brief(hit):
    data = {key: hit[key] for key in (
        "chunk_id", "skill_name", "source_path", "start_line", "end_line",
        "source_sha256", "content_sha256", "retrieval_score", "matched_terms")}
    return {**data, "preview": hit["content"][:180]}


def main(argv=None):
    try:
        result = _run(_parser(argv))
        code = 0
    except (EvidenceRagError, OSError, ValueError, KeyError) as exc:
        result, code = {"status": "blocked", "reason": str(exc)}, 2
    print(json.dumps(result, ensure_ascii=True, indent=2))
    return code
