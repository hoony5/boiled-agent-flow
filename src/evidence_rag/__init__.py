"""Source-anchored, multi-dimensional, local-first evidence retrieval.

The library never invokes LLMs, providers, JEV, network services or shell
commands. Domain relevance and execution authorization belong to adapters.
"""
from __future__ import annotations

from .errors import EvidenceRagError
from .utils import canonical, sha

__version__ = "0.1.0"
__all__ = ("EvidenceRagError", "sha", "canonical", "EvidenceIndex", "parse_markdown")


def __getattr__(name):
    if name == "EvidenceIndex":
        from .api import EvidenceIndex
        return EvidenceIndex
    if name == "parse_markdown":
        from .markdown import parse
        return parse
    raise AttributeError(name)
