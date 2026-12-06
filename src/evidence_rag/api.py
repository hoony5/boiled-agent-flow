"""Public compatibility API: native SQLite FTS, parsing and retrieval."""
from pathlib import Path
from ._native import call
from .store import rebuild


class EvidenceIndex:
    def __init__(self, database, *, allowed_roots=()):
        self.database = Path(database)
        self.allowed_roots = tuple(map(Path, allowed_roots))

    def rebuild(self, documents, *, references=()):
        resolver = references if callable(references) else None
        return rebuild(self.database, list(documents), include_references=bool(resolver),
                       attachment_resolver=resolver, allowed_roots=self.allowed_roots)

    def search(self, question, *, owner_names=(), dimensions=(), budget_bytes=16_000,
               ignored_terms=(), aliases=()):
        return call("rag_search", db=str(self.database), question=question,
                    roots=list(map(str, self.allowed_roots)), owners=list(owner_names),
                    dimensions=list(dimensions), budget_bytes=budget_bytes,
                    ignored_terms=list(ignored_terms), aliases=list(map(str, aliases)))

    def verify_sources(self):
        return call("rag_verify", db=str(self.database), roots=list(map(str, self.allowed_roots)))

    def info(self):
        return call("rag_info", db=str(self.database))
