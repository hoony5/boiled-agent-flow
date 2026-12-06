"""Evidence-only relative references, not permission to open or execute them."""
from __future__ import annotations

from pathlib import PurePosixPath
import re

from .errors import EvidenceRagError

REFERENCE_PATTERN = re.compile(
    r"(?<![A-Za-z0-9_])((?:references|scripts|assets)/[A-Za-z0-9_./~+\-]+)"
)

RESERVED = re.compile(
    r"^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\..*)?$", re.IGNORECASE
)


def safe_reference(value):
    _name_guard(value)
    _parts_guard(value.split("/"))
    return PurePosixPath(value)


def _name_guard(value):
    if (not isinstance(value, str) or not value or len(value) > 400 or
            "\\" in value or ":" in value or "\x00" in value or
            value.startswith("/")):
        raise EvidenceRagError("evidence_rag_reference_invalid")


def _parts_guard(parts):
    if (len(parts) > 15 or any(not part or part in {".", ".."} or
        RESERVED.fullmatch(part) or part.endswith((" ", ".")) for part in parts)):
        raise EvidenceRagError("evidence_rag_reference_unsafe")
