"""Native multi-dimensional lexical evidence labels."""
from functools import lru_cache
from ._native import call

VERSION = "agent-flow-skill-facets.v1"


def classify(content, *, start_char=0):
    raw = call("classify", content=content, start_char=start_char)
    return {name: raw[name] for name in dimensions() if name in raw}


@lru_cache(maxsize=1)
def dimensions():
    return tuple(call("dimensions"))
