# Rust Ballistic migration — v0.5.0

The five Python computational modules (trajectory, capacity, search, remaining, calibration) were replaced by a shared Rust kernel. Python compatibility types and ctypes transport are retained; there is no Python computational fallback. The old private journal reader and orchestration, and public QA and Evidence RAG are intentionally outside this migration.

## Verification (Windows AMD64, Rust 1.94.1, Python 3.14.7)

- Rust native contract tests: 11/11 passed.
- Existing public Python API regression: 117/117 passed through the native library.
- Private targeted Ballistic regression: 100/100 passed through the native library; real Chrome desktop/mobile smoke passed.
- Compared full JSON (including digests) with the original v0.4.0 implementation at commit 9ce56d7829b2975e3199581ceb4e33661bc78f36: 100 generated DAGs (seed 505, 1–8 tasks, finite and unknown durations, held tasks, 1–4 workers); schedule, bounded optimize, project and remaining for each DAG; 40 generated calibration sets with both fit methods. 480/480 equal.
- Standalone Rust CLI matched the compatibility API on the same compare request.

## Local scheduling measurement

32 tasks, 4 workers, deterministic DAG; 20 warmups per implementation, five samples of 100 calls each. Values are milliseconds per call including input/output transport. Existing Python: [1.935197, 2.129240, 2.239865, 2.846229, 3.277187]. Rust through ctypes: [1.235473, 0.756248, 0.793150, 1.037293, 1.351182]. Median 2.239865 versus 1.037293 ms, approximately 2.16x faster for this workload. Calls were measured in sequential groups on one shared machine, not a randomized controlled benchmark. This is not a system-wide speedup or an LLM performance claim.

Release artifact sizes on this host: executable 1,063,424 bytes; shared library 1,034,240 bytes. Binaries are build artifacts and are not committed. Windows x64 was actually built and exercised; other operating systems were not tested.
