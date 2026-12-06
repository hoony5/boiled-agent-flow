"""Read-path admission helpers; not an OS sandbox."""
import os
import re
import stat
from pathlib import Path
from .contracts import FlowError

EXCLUDED = {".git", ".codex", ".claude", "__pycache__", ".venv", "node_modules"}

SENSITIVE = re.compile(r"^(\.env(?:\..*)?|id_rsa|id_ed25519|.*\.(?:pem|p12|pfx|key))$", re.IGNORECASE)

WINDOWS_RESERVED = re.compile(r"^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\..*)?$", re.IGNORECASE)

def is_link(path: Path) -> bool:
    if path.is_symlink() or (hasattr(path, "is_junction") and path.is_junction()):
        return True
    if os.name != "nt":
        return False
    try:
        return bool(path.lstat().st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT)
    except FileNotFoundError:
        return False

def safe_relative(name: str) -> Path:
    if (not isinstance(name, str) or not name or "\x00" in name or
            "\\" in name or ":" in name or name.startswith("/")):
        raise FlowError("invalid_worker_relative_path")
    result = Path(name)
    if (result.is_absolute() or len(result.parts) > 15 or
            any(part in {"", ".", ".."} or part.casefold() in EXCLUDED or
                WINDOWS_RESERVED.fullmatch(part) or part.endswith((" ", ".")) or
                SENSITIVE.fullmatch(part)
                for part in name.split("/"))):
        raise FlowError("unsafe_or_sensitive_worker_path")
    if len(name) > 400:
        raise FlowError("worker_path_too_long")
    return result

def _file_identity(info):
    return (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns,
            info.st_ctime_ns, info.st_nlink)

def _same_open_file(a, b):
    # Windows path stat and CRT fstat report different creation/change times.
    if os.name == "nt":
        return (a.st_dev, a.st_ino, a.st_size, a.st_mtime_ns, a.st_nlink) == (
            b.st_dev, b.st_ino, b.st_size, b.st_mtime_ns, b.st_nlink)
    return _file_identity(a) == _file_identity(b)
