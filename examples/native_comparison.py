"""Compare two pinned native builds with their respective Python bridges.

Run from the candidate checkout with --baseline DIR containing src/ and the
baseline DLLs (or shared libraries). No provider, model or network calls.
Timing includes the Python ABI wrapper; peak RSS is whole-process memory.
"""
from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import tempfile
import time


def peak_bytes():
    if sys.platform != "win32":
        import resource
        value = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
        return value if sys.platform == "darwin" else value * 1024
    class Counters(ctypes.Structure):
        _fields_ = [("cb", ctypes.c_ulong), ("faults", ctypes.c_ulong)] + [
            (name, ctypes.c_size_t) for name in (
                "peak", "working", "quota_peak_paged", "quota_paged",
                "quota_peak_nonpaged", "quota_nonpaged", "pagefile", "peak_pagefile")]
    counters = Counters()
    counters.cb = ctypes.sizeof(counters)
    current = ctypes.windll.kernel32.GetCurrentProcess
    current.restype = ctypes.c_void_p
    read = ctypes.windll.psapi.GetProcessMemoryInfo
    read.argtypes = [ctypes.c_void_p, ctypes.POINTER(Counters), ctypes.c_ulong]
    if not read(current(), ctypes.byref(counters), counters.cb):
        raise OSError("GetProcessMemoryInfo failed")
    return counters.peak


def tasks(n, shape):
    result = {}
    for i in range(n):
        deps = []
        if i:
            parent = (i - 1) // 2 if shape == "forest" else i - 1
            deps.append(f"t{parent:05}")
        if shape == "joined" and i > 2:
            deps.append(f"t{i-3:05}")
        result[f"t{i:05}"] = {"depends_on": deps}
    return result


def samples(start, n):
    return [{"run_id": f"run-{i}", "task_id": "task", "cohort": "local",
             "source_sha256": f"{i:064x}", "declared": {"lower": 100, "upper": 200},
             "observed_ms": 50 + i % 220} for i in range(start, start + n)]


def operation(case, run):
    from agent_flow_core.ballistic_native import call as ballistic
    from evidence_rag._native import call as evidence, read_artifact_snapshot
    if case in {"chain", "forest", "joined"}:
        graph = tasks({"chain": 12000, "forest": 12000, "joined": 1500}[case], case)
        return lambda: evidence("dispatch_priority", tasks=graph)
    if case == "schedule":
        graph = tasks(800, "forest")
        for i, row in enumerate(graph.values()):
            row["duration"] = {"lower": 1 + i % 11, "upper": 15 + i % 13}
        return lambda: ballistic("schedule", tasks=graph, max_workers=16)
    if case == "fit":
        train, holdout = samples(1, 2500), samples(3000, 2500)
        return lambda: ballistic("fit", training=train, holdout=holdout, cohort="local",
                                 target_per_mille=900)
    return lambda: read_artifact_snapshot(run, "payload.bin")


def worker(case, run):
    op = operation(case, run)
    for _ in range(3):
        op()
    durations = []
    for _ in range(15):
        start = time.perf_counter_ns()
        value = op()
        durations.append((time.perf_counter_ns() - start) / 1e6)
        del value
    value = op()
    if case == "artifact":
        digest, raw = value
        assert digest == hashlib.sha256(raw).hexdigest()
        fingerprint = digest
    else:
        fingerprint = hashlib.sha256(json.dumps(value, sort_keys=True,
                                                separators=(",", ":")).encode()).hexdigest()
    return {"p50_ms": statistics.median(durations), "p95_ms": sorted(durations)[14],
            "samples_ms": durations, "peak_process_bytes": peak_bytes(), "result_sha256": fingerprint}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--worker", nargs=2)
    args = parser.parse_args()
    if args.worker:
        print(json.dumps(worker(*args.worker)))
        return
    root = Path(__file__).resolve().parents[1]
    baseline = args.baseline.resolve()
    suffix = {"win32": ( "", ".dll"), "darwin": ("lib", ".dylib")}.get(
        sys.platform, ("lib", ".so"))
    result = {"platform": platform.platform(), "python": platform.python_version(),
              "baseline": "8483b67", "repetitions": 15, "warmups": 3, "cases": {}, "binary_bytes": {}}
    with tempfile.TemporaryDirectory() as tmp:
        run = Path(tmp) / "run"
        (run / "artifacts").mkdir(parents=True)
        (run / "artifacts/payload.bin").write_bytes(bytes(range(256)) * 31250)
        envs = {}
        for arm in ("before", "after"):
            env = dict(os.environ, PYTHONPATH=str((baseline if arm == "before" else root) / "src"))
            for crate in ("ballistic", "evidence", "process", "transport"):
                name = suffix[0] + f"boiled_{crate}" + ("_core" if crate in {"ballistic", "evidence"} else "") + suffix[1]
                lib = (baseline if arm == "before" else root / "native" / crate / "target/release") / name
                result["binary_bytes"].setdefault(crate, {})[arm] = lib.stat().st_size
                env[f"BOILED_{crate.upper()}_LIBRARY"] = str(lib)
            envs[arm] = env
        for i, case in enumerate(("chain", "forest", "joined", "schedule", "fit", "artifact")):
            pair = {}
            for arm in (("before", "after") if i % 2 == 0 else ("after", "before")):
                raw = subprocess.check_output([sys.executable, __file__, "--worker", case, str(run)],
                                              env=envs[arm], text=True)
                pair[arm] = json.loads(raw)
            assert pair["before"]["result_sha256"] == pair["after"]["result_sha256"], case
            pair["speedup_p50"] = pair["before"]["p50_ms"] / pair["after"]["p50_ms"]
            result["cases"][case] = pair
            print(case, round(pair["speedup_p50"], 3), flush=True)
    args.out.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
