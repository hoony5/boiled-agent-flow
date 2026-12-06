"""Compatibility API for native bounded artifact receipts."""
from base64 import b64decode
from .evidence_native import native

MAX_BYTES = 10_000_000


def artifact_evidence(run, relative):
    return native("artifact_receipt", run=str(run), relative=relative)


def read_artifact(run, relative):
    result = native("artifact_read", run=str(run), relative=relative)
    return result["receipt"], b64decode(result["raw_base64"])
