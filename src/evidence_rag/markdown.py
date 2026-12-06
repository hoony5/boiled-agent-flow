"""Read immutable SKILL.md into byte-exact Markdown source chunks."""
from __future__ import annotations

from pathlib import Path
import re

from .errors import EvidenceRagError as FlowError
from .utils import sha
from .facets import VERSION as FACET_VERSION, classify

VERSION = "agent-flow-skill-chunks.v1"
MAX_CHARS = 3400
MAX_SOURCE_BYTES = 96_000
HEAD = re.compile(r"^(#{1,6})\s+(.+?)\s*#*\s*$")
FENCE = re.compile(r"^\s*([\x60~]{3,})")


def parse(path, *, expected_sha=None):
    source = Path(path)
    raw = _source(source, expected_sha)
    text = raw.decode("utf-8")
    lines = text.splitlines(keepends=True)
    front = _frontmatter_end(lines)
    metadata = _metadata(lines[:front], source)
    key = sha((str(source.resolve()) + ":" + sha(raw)).encode("utf-8"))
    return {**_source_record(source, raw, metadata),
            "chunks": _chunks(lines, front, key)}


def _source_record(source, raw, metadata):
    return {"schema_version": VERSION, "facet_version": FACET_VERSION,
            "name": metadata["name"], "description": metadata["description"],
            "description_origin": metadata["description_origin"],
            "path": str(source.resolve()), "source_sha256": sha(raw),
            "source_bytes": len(raw), "metadata": metadata}


def _source(path, expected):
    if path.is_symlink() or not path.is_file() or path.stat().st_size > MAX_SOURCE_BYTES:
        raise FlowError("skill_rag_source_unavailable_or_unsafe")
    raw = path.read_bytes()
    if expected and sha(raw) != expected:
        raise FlowError("skill_rag_source_sha_drift")
    try:
        raw.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise FlowError("skill_rag_source_not_utf8") from exc
    return raw


def _frontmatter_end(lines):
    if not lines or lines[0].strip("\ufeff \t\r\n") != "---":
        return 0
    for index, line in enumerate(lines[1:400], start=1):
        if line.strip() in {"---", "..."}:
            return index + 1
    raise FlowError("skill_rag_frontmatter_unclosed")


def _metadata(lines, source):
    name = _scalar(lines, "name") or source.parent.name
    description = _scalar(lines, "description")
    return {"name": name, "description": description,
            "description_origin": "frontmatter" if description else "unprovided",
            "frontmatter_sha256": sha("".join(lines).encode("utf-8"))}


def _scalar(lines, key):
    for index, line in enumerate(lines):
        match = re.match(r"^" + re.escape(key) + r":\s*(.*)$", line)
        if match:
            return _field_value(lines, index, match.group(1).strip())
    return ""


def _field_value(lines, index, raw):
    if raw in {">", ">-", ">+", "|", "|-", "|+"}:
        return _folded(lines, index, raw[:1])
    return raw.strip(" '\"\t\r\n")


def _folded(lines, index, mode):
    values = []
    for line in lines[index + 1:]:
        if line and not line[0].isspace():
            break
        values.append(line.strip())
    return (" ".join(values) if mode == ">" else "\n".join(values)).strip()


def _chunks(lines, front, digest):
    offsets = _offsets(lines)
    sections = _sections(lines, front)
    result = []
    for begin, end, headings in sections:
        result.extend(_split(lines, offsets, begin, end, headings, digest))
    return result


def _offsets(lines):
    chars, bytes_ = [0], [0]
    for line in lines:
        chars.append(chars[-1] + len(line))
        bytes_.append(bytes_[-1] + len(line.encode("utf-8")))
    return chars, bytes_


def _sections(lines, first):
    stack, marks, fence = [], [(first, ())], None
    for index in range(first, len(lines)):
        stack, fence, entry = _scan_line(lines[index], stack, fence)
        if entry is not None:
            marks.append((index, entry))
    return _segments(marks, len(lines))


def _scan_line(line, stack, fence):
    marker = FENCE.match(line)
    if marker:
        return stack, _fence_state(fence, marker.group(1)[0]), None
    heading = HEAD.match(line) if not fence else None
    if heading is None:
        return stack, fence, None
    new = _heading_stack(stack, len(heading.group(1)), heading.group(2))
    return new, fence, tuple(name for _, name in new)


def _fence_state(current, marker):
    return None if current == marker else (marker if current is None else current)


def _heading_stack(stack, level, title):
    return [entry for entry in stack if entry[0] < level] + [(level, title.strip())]


def _segments(marks, last):
    return [(begin, end, headings) for index, (begin, headings) in enumerate(marks)
            if (end := (marks[index + 1][0] if index + 1 < len(marks) else last)) > begin]


def _split(lines, offsets, begin, end, headings, digest):
    spans = _partitions(lines, begin, end)
    return [_chunk(lines, offsets, start, stop, headings, digest)
            for start, stop in spans]


def _partitions(lines, begin, end):
    spans, start, length, fence = [], begin, 0, None
    for index in range(begin, end):
        line = lines[index]
        if _over_boundary(length, line, fence):
            spans.append((start, index))
            start, length = index, 0
        length += len(line)
        marker = FENCE.match(line)
        if marker:
            fence = _fence_state(fence, marker.group(1)[0])
    if start < end:
        spans.append((start, end))
    return spans


def _over_boundary(length, line, fence):
    return bool(length and length + len(line) > MAX_CHARS and fence is None)


def _chunk(lines, offsets, begin, end, headings, digest):
    chars, bytes_ = offsets
    content = "".join(lines[begin:end])
    content_sha = sha(content.encode("utf-8"))
    identity = (digest + ":" + str(bytes_[begin]) + ":" + content_sha).encode()
    return {"chunk_id": sha(identity), "content": content,
            "content_sha256": content_sha, "heading_path": list(headings),
            **_range(offsets, begin, end),
            "facets": classify(content, start_char=chars[begin])}


def _range(offsets, begin, end):
    chars, bytes_ = offsets
    return {"start_line": begin + 1, "end_line": end,
            "start_char": chars[begin], "end_char": chars[end],
            "start_byte": bytes_[begin], "end_byte": bytes_[end]}
