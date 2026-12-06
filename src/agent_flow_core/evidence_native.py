"""Translate native evidence errors for existing QA consumers."""
from evidence_rag._native import call
from evidence_rag.errors import EvidenceRagError
from .contracts import FlowError


def native(op, **fields):
    try:
        return call(op, **fields)
    except EvidenceRagError as exc:
        raise FlowError(str(exc)) from exc
