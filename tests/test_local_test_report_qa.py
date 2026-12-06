"""Operator test-report QA is hash pinned, bounded and never a product claim."""
from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BASE / "src"))

from agent_flow_core.contracts import FlowError, sha
from agent_flow_core.local_test_report_qa import evaluate


class PinnedTestReportTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.file = Path(temp.name) / "operator-report.xml"
        self.required = ["ac-review", "ac-build"]
        self._write(self._junit())

    def _write(self, content):
        self.file.write_text(content, encoding="utf-8")
        self.digest = sha(self.file.read_bytes())

    def _junit(self, error=""):
        return ('<testsuite><testcase name="ac-review"/>'
                '<testcase name="ac-build">' + error + '</testcase></testsuite>')

    def _evaluate(self, fmt="junit", digest=None):
        return evaluate(self.file, digest or self.digest, "review-task",
                        self.required, fmt)

    def test_good_junit_report_maps_exact_acceptance_ids(self):
        outcome = self._evaluate()
        self.assertEqual((outcome["passed"], outcome["failed"]), (2, 0))
        self.assertFalse(outcome["independently_authenticated"])
        self.assertFalse(outcome["tests_executed_by_importer"])

    def test_failed_junit_case_is_not_accepted(self):
        self._write(self._junit('<failure message="broken"/>'))
        self.assertEqual(self._evaluate()["failed"], 1)

    def test_skipped_case_cannot_become_a_pass(self):
        self._write(self._junit('<skipped/>'))
        self.assertEqual((self._evaluate()["passed"], self._evaluate()["failed"]), (1, 1))

    def test_changed_report_bytes_fail_sha_contract(self):
        before = self.digest
        self._write(self._junit('<failure/>'))
        with self.assertRaisesRegex(FlowError, "qa_test_report_hash_drift"):
            self._evaluate(digest=before)

    def test_missing_expected_or_extra_test_identity_is_rejected(self):
        self._write('<testsuite><testcase name="different"/></testsuite>')
        with self.assertRaisesRegex(FlowError, "test_identity_mismatch"):
            self._evaluate()

    def test_duplicate_case_ids_are_rejected(self):
        self._write(self._junit() + "")
        self._write('<testsuite><testcase name="ac-review"/>'
                    '<testcase name="ac-review"/></testsuite>')
        with self.assertRaisesRegex(FlowError, "duplicate_test_id"):
            self._evaluate()

    def test_xml_entity_declaration_is_rejected(self):
        self._write('<!DOCTYPE root [<!ENTITY x "untrusted">]>' + self._junit())
        with self.assertRaisesRegex(FlowError, "xml_external_entities_forbidden"):
            self._evaluate()

    def test_trx_can_represent_explicit_test_failures(self):
        self._write('<TestRun><Results><UnitTestResult testName="ac-review" '
                    'outcome="Passed"/><UnitTestResult testName="ac-build" '
                    'outcome="Failed"/></Results></TestRun>')
        self.assertEqual((self._evaluate("trx")["passed"],
                          self._evaluate("trx")["failed"]), (1, 1))

    def test_untrusted_or_unsupported_test_format_is_rejected(self):
        with self.assertRaisesRegex(FlowError, "test_report_format_invalid"):
            self._evaluate("python")


if __name__ == "__main__":
    unittest.main()
