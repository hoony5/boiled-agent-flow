"""Native relevance/diversity ordering; retain caller row identities."""
from ._native import call


def order(hits, *, score_key="retrieval_score", owner_key="skill_name"):
    rows = [{score_key: h[score_key], owner_key: h[owner_key]} for h in hits]
    selected = call("diversity", hits=rows, score_key=score_key, owner_key=owner_key)
    return [hits[i] for i in selected]
