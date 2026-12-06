"""Compatibility entry point for the native immutable Markdown parser."""
from ._native import call
VERSION = "agent-flow-skill-chunks.v1"
MAX_CHARS = 3400
MAX_SOURCE_BYTES = 96_000


def parse(path, *, expected_sha=None):
    return call("parse_markdown", path=str(path), expected_sha=expected_sha)
