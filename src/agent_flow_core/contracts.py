"""Canonical identities and byte evidence primitives extracted from Agent Flow."""
import hashlib
import json
import re

RUNTIME_ID = re.compile(r"(?=.{1,64}\Z)(?:[a-z][a-z0-9_-]{0,63}|[a-z][a-z0-9]{1,2}-[A-Z][A-Z0-9]{1,3}-(?:00[1-9]|0[1-9][0-9]|[1-9][0-9]{2,}))\Z")
ID = RUNTIME_ID

class FlowError(ValueError):
    pass

def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()

def canonical(data: object) -> bytes:
    return json.dumps(data, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode("utf-8")

def validate_id(value: object, label: str) -> str:
    if not isinstance(value, str) or ID.fullmatch(value) is None:
        raise FlowError("invalid_identifier:" + label)
    return value
