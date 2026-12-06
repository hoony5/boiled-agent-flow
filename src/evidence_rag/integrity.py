"""Native source and citation verification; host root admission adapter."""
from base64 import b64decode
from pathlib import Path
from ._native import call
from .errors import EvidenceRagError


def _root_guard(path, roots):
    if not roots:
        return
    resolved = Path(path).resolve()
    if not any(resolved.is_relative_to(Path(root).resolve()) for root in roots):
        raise EvidenceRagError("evidence_rag_source_outside_allowed_roots")


def read_verified(source, digest, *, roots=()):
    return b64decode(call("read_verified", path=str(source), sha256=digest,
                          roots=list(map(str, roots))))


def verify_chunk(hit, *, cache=None, roots=()):
    # Native verifier checks the source digest and the exact cited byte span.
    # The public native search owns its per-query cache. Host callbacks still
    # accept this argument for compatibility.
    call("verify_chunk", hit=hit, roots=list(map(str, roots)))
    return hit
