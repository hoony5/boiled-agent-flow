"""Standalone contract tests: no imports from Agent Flow scripts are required."""
from __future__ import annotations

from pathlib import Path
import sys
import tempfile
import unittest

SOURCE = Path(__file__).resolve().parents[1] / "src"
sys.path.insert(0, str(SOURCE))

from evidence_rag import EvidenceIndex, EvidenceRagError, parse_markdown, sha
from evidence_rag.facets import dimensions
from evidence_rag.fts import candidates, terms
from evidence_rag.integrity import verify_chunk


class EvidenceRagModuleTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.docs = self.root / "knowledge"
        self.docs.mkdir()
        self.database = self.root / "index.sqlite3"
        self.index = EvidenceIndex(self.database, allowed_roots=[self.docs])

    def _document(self, name, content):
        target = self.docs / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content, encoding="utf-8")
        return {"name": name, "path": str(target), "sha256": sha(target.read_bytes())}

    def _records(self):
        guide = self._document("guides/storage.md", _storage_guide())
        other = self._document("guides/observability.md", _observability_guide())
        return [guide, other]

    def test_generic_documents_can_build_without_agent_flow(self):
        result = self.index.rebuild(self._records())
        self.assertEqual(result["sources"], 2)
        self.assertGreaterEqual(result["chunks"], 3)
        self.assertEqual(self.index.verify_sources()["sources"], 2)

    def test_search_returns_sha_verified_original_byte_spans(self):
        self.index.rebuild(self._records())
        result = self.index.search("transaction rollback safety")
        self.assertGreater(len(result["hits"]), 0)
        self._verify_hits(result["hits"])

    def _verify_hits(self, hits):
        for hit in hits:
            self.assertEqual(verify_chunk(hit), hit)
            self.assertTrue(hit["source_sha256"])
            self.assertTrue(hit["content_sha256"])

    def test_source_change_fails_closed(self):
        entry = self._document("storage.md", _storage_guide())
        self.index.rebuild([entry])
        target = Path(entry["path"])
        target.write_text(target.read_text(encoding="utf-8") + "changed")
        with self.assertRaisesRegex(EvidenceRagError, "source_sha_drift"):
            self.index.search("transaction rollback safety")

    def test_failed_rebuild_preserves_previous_index(self):
        valid = self._document("storage.md", _storage_guide())
        self.index.rebuild([valid])
        changed = {**valid, "sha256": "0" * 64}
        with self.assertRaisesRegex(EvidenceRagError, "sha_drift"):
            self.index.rebuild([changed])
        self.assertEqual(self.index.verify_sources()["sources"], 1)

    def test_only_explicit_roots_are_allowed(self):
        outside = self.root / "outside.md"
        outside.write_text(_storage_guide(), encoding="utf-8")
        with self.assertRaisesRegex(EvidenceRagError, "outside_allowed_roots"):
            self.index.rebuild([{"name": "out", "path": str(outside)}])

    def test_no_implicit_limit_on_number_of_documents(self):
        rows = [self._document(f"work/{idx}.md", _storage_guide())
                for idx in range(6)]
        self.index.rebuild(rows)
        result = self.index.search("transaction rollback", budget_bytes=20_000)
        self.assertGreater(len({r["skill_name"] for r in result["hits"]}), 3)

    def test_context_budget_not_document_count_is_limit(self):
        self.index.rebuild(self._records())
        result = self.index.search("transaction rollback", budget_bytes=450)
        self.assertLessEqual(result["used_bytes"], 450)
        self.assertGreaterEqual(result["skipped_for_budget"], 1)

    def test_chunk_evidence_spans_and_multidimensional_facets(self):
        entry = self._document("storage.md", _storage_guide())
        document = parse_markdown(entry["path"], expected_sha=entry["sha256"])
        original = Path(entry["path"]).read_bytes()
        self.assertGreaterEqual(len(dimensions()), 21)
        for chunk in document["chunks"]:
            self.assertEqual(original[chunk["start_byte"]:chunk["end_byte"]],
                             chunk["content"].encode("utf-8"))

    def test_fts_sql_injection_is_data_not_statement(self):
        self.index.rebuild(self._records())
        result = self.index.search('rollback" OR DROP TABLE source_documents')
        self.assertIsInstance(result["hits"], list)
        self.assertEqual(self.index.verify_sources()["sources"], 2)

    def test_bounded_explicit_reference_file_ingestion(self):
        root = self._document("package/SKILL.md", _storage_guide())
        ref = self._document("package/references/detail.md", _observability_guide())
        self.index.rebuild([root], references=lambda _path: [root["path"], ref["path"]])
        self.assertEqual(self.index.verify_sources()["sources"], 2)

    def test_reused_v1_schema_metadata_is_versioned(self):
        self.index.rebuild(self._records())
        versions = self.index.info()
        self.assertEqual(versions["store_version"], "agent-flow-skill-rag-store.v1")
        self.assertEqual(versions["chunk_version"], "agent-flow-skill-chunks.v1")


def _storage_guide():
    return ("---\nname: StorageGuide\ndescription: >-\n"
            "  Transaction rollback, retry and safe deployment for storage.\n---\n"
            "# Recovery\nMeasure transaction failures before repairs.\n"
            "## Preconditions\nAlways use a database snapshot.\n"
            "## Procedure\nRun rollback and verify the transaction log.\n")


def _observability_guide():
    return ("# Observability\nRecord trace IDs and monitor latency.\n"
            "## Verification\nVerify logs and alerts for failures.\n")


if __name__ == "__main__":
    unittest.main()
