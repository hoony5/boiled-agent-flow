"""Compatibility API for native bounded artifact receipts."""
from evidence_rag._native import read_artifact_snapshot
from evidence_rag.errors import EvidenceRagError
from .contracts import FlowError
from .evidence_native import native

MAX_BYTES = 10_000_000


def artifact_evidence(run, relative):
    return native("artifact_receipt", run=str(run), relative=relative)


def read_artifact(run, relative, *, expected=None, strict_json=False):
    """Return the receipt and exact bytes from one verified native snapshot."""
    try:
        digest, raw = read_artifact_snapshot(
            run, relative, expected=expected, strict_json=strict_json)
    except EvidenceRagError as exc:
        raise FlowError(str(exc)) from exc
    return {"path": relative, "size": len(raw), "sha256": digest}, raw
