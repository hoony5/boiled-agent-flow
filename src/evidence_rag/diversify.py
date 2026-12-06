"""Relevance and diversity by source owner, not a fixed count of documents."""
from __future__ import annotations

from collections import defaultdict


def order(hits, *, score_key="retrieval_score", owner_key="skill_name"):
    if not hits:
        return []
    best = max(row[score_key] for row in hits)
    eligible = [row for row in hits if row[score_key] >= max(5, best * .68)]
    return _interleave(_group(eligible, owner_key), score_key)


def _group(hits, key):
    groups = defaultdict(list)
    for hit in hits:
        groups[hit[key]].append(hit)
    return groups


def _interleave(groups, key):
    output = []
    for depth in range(max(map(len, groups.values()), default=0)):
        rows = [items[depth] for items in groups.values() if depth < len(items)]
        output.extend(sorted(rows, key=lambda item: -item[key]))
    return output
