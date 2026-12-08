"""Real Windows process creation; no model execution or network access."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import sys
import tempfile
import time
import unittest
import uuid
from unittest.mock import patch

from evidence_rag import _process
from evidence_rag.errors import EvidenceRagError


@unittest.skipIf(sys.platform == "win32", "non-Windows process boundary")
class UnsupportedPlatformTests(unittest.TestCase):
    def test_process_control_is_denied_before_loading_native_library(self):
        with (patch("evidence_rag._process.ctypes.CDLL") as load,
              self.assertRaisesRegex(EvidenceRagError, "relay_job_guard_windows_only")):
            _process.request("create")
        load.assert_not_called()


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

    def test_explicit_environment_and_stdin(self):
        data = b"raw\x00\xff\r\n" * 10000
        with patch.dict(os.environ, {"AF_AMBIENT_CANARY": "must-not-inherit"}):
            self._pipe_roundtrip(data)
        result = json.loads(self.log.read_text("utf-8"))
        import hashlib
        self.assertEqual(result, [None, "\uac00\ub098", hashlib.sha256(data).hexdigest()])

    def _pipe_roundtrip(self, data):
        read_fd, write_fd = os.pipe()
        with os.fdopen(read_fd, "rb") as inp, os.fdopen(write_fd, "wb") as writer:
            with self.log.open("xb") as out, job() as handle:
                self._start_pipe(handle, inp, out)
                inp.close()
                self._send_input(handle, writer, data)

    def _send_input(self, handle, writer, data):
        self.assertTrue(_process.request("resume", handle=handle))
        writer.write(data)
        writer.close()
        self.assertEqual(_process.request("wait", handle=handle, timeout_ms=5000), 0)

    def _start_pipe(self, handle, inp, out):
        import msvcrt
        env = {"SystemRoot": os.environ["SystemRoot"], "AF_EXPLICIT": "\uac00\ub098"}
        code = self._echo_code()
        fd = msvcrt.get_osfhandle(out.fileno())
        _process.request("spawn", handle=handle, argv=[sys.executable, "-B", "-c", code],
                         gate=False, stdin=msvcrt.get_osfhandle(inp.fileno()), env=env,
                         stdout=fd, stderr=fd)

    def _echo_code(self):
        return ("import os,sys,json,hashlib;"
                "print(json.dumps([os.getenv('AF_AMBIENT_CANARY'),os.getenv('AF_EXPLICIT'),"
                "hashlib.sha256(sys.stdin.buffer.read()).hexdigest()]))")

    def test_invalid_environment_never_creates_or_retries(self):
        cases = [
            ({"Path": "a", "PATH": "b"}, "duplicate_process_environment"),
            ({"A=B": "x"}, "invalid_process_environment"),
            ({"A": "x\x00y"}, "invalid_process_environment"),
            ({"A": 1}, "invalid_process_environment"),
        ]
        for env, reason in cases:
            with self.subTest(env=env):
                self._reject_spawn(reason, gate=False, env=env)

    def test_invalid_stdin_and_gate_combinations(self):
        self._reject_spawn("invalid_process_stdin_gate_pair", gate=True, stdin=1)
        self._reject_spawn("invalid_process_stdio", gate=False, stdin=0)

    def _reject_spawn(self, reason, **fields):
        with job() as handle:
            argv = [sys.executable, "-B", "-c", "pass"]
            with self.assertRaisesRegex(EvidenceRagError, reason):
                _process.request("spawn", handle=handle, argv=argv, **fields)
            with self.assertRaisesRegex(EvidenceRagError, "already_created"):
                _process.request("spawn", handle=handle, argv=argv, gate=False)

    def test_distinct_stdout_and_stderr_handles(self):
        import msvcrt
        err = self.root / "stderr.log"
        with self.log.open("xb") as out, err.open("xb") as error, job() as handle:
            self._spawn_split(handle, msvcrt.get_osfhandle(out.fileno()),
                              msvcrt.get_osfhandle(error.fileno()))
            self._wait(handle)
        self.assertEqual(self.log.read_bytes().splitlines(), [b"stdout"])
        self.assertEqual(err.read_bytes().splitlines(), [b"stderr"])

    def _spawn_split(self, handle, stdout, stderr):
        code = "import sys;print('stdout');print('stderr',file=sys.stderr)"
        _process.request("spawn", handle=handle, argv=[sys.executable, "-B", "-c", code],
                         gate=False, stdout=stdout, stderr=stderr)

    def test_kill_is_owned_job_only_and_drains_descendant(self):
        marker = self.root / "child-ready"
        with self.log.open("xb") as out, job() as handle:
            spawn(handle, self._tree_args(marker), out)
            self.assertTrue(_process.request("resume", handle=handle))
            self._ready(marker)
            self.assertNotEqual(_process.request("kill", handle=handle), 0)
        self.assertFalse((self.root / "escaped").exists())

    def test_repeated_kill_is_terminal_and_preserves_exit_code(self):
        marker = self.root / "never"
        with self.log.open("xb") as out, job() as handle:
            spawn(handle, self._touch_args(marker), out)
            code = _process.request("kill", handle=handle)
            self.assertNotEqual(code, 0)
            self.assertEqual(_process.request("kill", handle=handle), code)
            self.assertEqual(_process.request("poll", handle=handle), code)
            with self.assertRaisesRegex(EvidenceRagError, "stop_requested"):
                _process.request("resume", handle=handle)
        self.assertFalse(marker.exists())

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
