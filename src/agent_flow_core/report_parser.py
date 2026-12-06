"""Native report counts; compatibility XML tree for host-only inspectors."""
from base64 import b64encode
import xml.etree.ElementTree as ET
from .contracts import FlowError
from .evidence_native import native


def localname(tag: str) -> str:
    return tag.rsplit("}", 1)[-1]


def parse_report(raw: bytes, fmt: str) -> dict:
    return native("qa_counts", raw_base64=b64encode(raw).decode("ascii"), fmt=fmt)


def parse_report_tree(raw: bytes, fmt: str):
    return parse_report(raw, fmt), parse_xml_root(raw)


def parse_xml_root(raw: bytes):
    if not 1 <= len(raw) <= 2_000_000:
        raise FlowError("invalid_test_report_size")
    normalized = raw.replace(b"\x00", b"").upper()
    if b"<!DOCTYPE" in normalized or b"<!ENTITY" in normalized:
        raise FlowError("xml_external_entities_forbidden")
    try:
        return ET.fromstring(raw)
    except ET.ParseError as exc:
        raise FlowError("test_report_not_valid_xml") from exc
