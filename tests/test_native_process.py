"""Real Windows process creation; no model execution or network access."""
from contextlib import contextmanager
import json
from pathlib import Path
import sys
import tempfile
import time
import unittest
import uuid

from evidence_rag import _process
from evidence_rag.errors import EvidenceRagError


@contextmanager
def job(name=None):
    handle = _process.request("create", name=name)
    try:
        yield handle
    finally:
        _process.request("close", handle=handle)


def spawn(handle, args, output, cwd=None):
    import msvcrt
    fd = msvcrt.get_osfhandle(output.fileno())
    return _process.request("spawn", handle=handle, argv=[sys.executable, "-B", *args],
                            cwd=str(cwd) if cwd else None, gate=False, stdout=fd, stderr=fd)


@unittest.skipUnless(sys.platform == "win32", "Windows native Job ABI")
class NativeProcessTests(unittest.TestCase):
    def setUp(self):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        self.root = Path(td.name)
        self.log = self.root / "out.log"

    def test_suspended_child_only_runs_after_release(self):
        marker = self.root / "started"
        with self.log.open("xb") as out, job() as handle:
            spawn(handle, self._touch_args(marker), out)
            self._assert_suspended(handle, marker)
            self._wait(handle)
        self.assertTrue(marker.exists())

    def _touch_args(self, marker):
        return ["-c", "from pathlib import Path;Path(__import__('sys').argv[1]).touch()", str(marker)]

    def _assert_suspended(self, handle, marker):
        time.sleep(.15)
        self.assertFalse(marker.exists())
        self.assertIsNone(_process.request("poll", handle=handle))

    def test_close_before_release_never_executes(self):
        marker = self.root / "never"
        with self.log.open("xb") as out, job() as handle:
            spawn(handle, self._touch_args(marker), out)
        self.assertFalse(marker.exists())

    def test_windows_argv_and_cwd_exact(self):
        args = ["", "space here", 'a"b', "tail\\", "two\\\\", "unicode-\uac00\ub098-\U0001f680"]
        self._echo_args(args)
        cwd, actual = json.loads(self.log.read_text("utf-8"))
        self.assertEqual(Path(cwd), self.root)
        self.assertEqual(actual, args)

    def _echo_args(self, args):
        with self.log.open("xb") as out, job() as handle:
            spawn(handle, ["-c", "import os,sys,json;print(json.dumps([os.getcwd(),sys.argv[1:]]))", *args], out, self.root)
            self._wait(handle)

    def _wait(self, handle):
        self.assertTrue(_process.request("resume", handle=handle))
        self.assertEqual(_process.request("wait", handle=handle, timeout_ms=5000), 0)

    def test_named_job_one_creation_and_closed_handle(self):
        name = "Local\\AgentFlowRelay_" + uuid.uuid4().hex
        with job(name) as handle:
            self._assert_duplicate(name)
        self.assertIsNone(_process.request("active_job_processes", name=name))
        with self.assertRaisesRegex(EvidenceRagError, "invalid_process_handle"):
            _process.request("poll", handle=handle)

    def _assert_duplicate(self, name):
        self.assertEqual(_process.request("active_job_processes", name=name), 0)
        with self.assertRaisesRegex(EvidenceRagError, "already_exists"):
            _process.request("create", name=name)

    def test_failed_spawn_cannot_be_retried(self):
        with job() as handle:
            with self.assertRaisesRegex(EvidenceRagError, "absolute_exe"):
                _process.request("spawn", handle=handle, argv=["not-absolute"], gate=False)
            with self.assertRaisesRegex(EvidenceRagError, "already_created"):
                _process.request("spawn", handle=handle, argv=["not-absolute"], gate=False)

    def test_kill_is_owned_job_only_and_drains_descendant(self):
        marker = self.root / "child-ready"
        with self.log.open("xb") as out, job() as handle:
            spawn(handle, self._tree_args(marker), out)
            self.assertTrue(_process.request("resume", handle=handle))
            self._ready(marker)
            self.assertNotEqual(_process.request("kill", handle=handle), 0)
        self.assertFalse((self.root / "escaped").exists())

    def _tree_args(self, marker):
        child = "import time;from pathlib import Path;time.sleep(10);Path('escaped').touch()"
        code = ("import subprocess,sys,time;from pathlib import Path;"
                + f"subprocess.Popen([sys.executable,'-c',{child!r}],cwd={str(self.root)!r});"
                + f"Path({str(marker)!r}).touch();time.sleep(30)")
        return ["-c", code]

    def _ready(self, marker):
        end = time.monotonic() + 5
        while not marker.exists() and time.monotonic() < end:
            time.sleep(.02)
        self.assertTrue(marker.exists())
