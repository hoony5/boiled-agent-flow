# Native SSE and round receipt migration (v0.13.0)

## Scope and evidence

Incremental SSE decoding and operational summaries use a synchronous native callback ABI; Python supplies actual bytes and elapsed time. The final response remains untrusted and is returned for the existing host validation. Per-round usage, stream summaries, usage totals, cost and cache coverage use a combined native operation. Cost batches (128-row chunks in the host) are used in historical feature metrics. The original HTTP transport, model execution, credentials, journal authority, general host-object serialization and acceptance stay in Python. Unknown cache TTL is mapped to the original unknown/mixed meaning, fixing a prior host compatibility regression.

Windows x64, previous v0.12.0 host baseline and v0.11.0 Decimal estimate baseline:
- 180 generated SSE fixtures: decoded event lists and final response/summary matched the previous Python implementation; 11 failure cases matched.
- A 65 MiB (68,157,440-byte) delta was processed using borrowed-line callbacks, with only byte counts retained in the summary. This is an in-memory synthetic stream, not a real-provider result or peak-memory benchmark.
- 320 per-round usage cases, 160 aggregate round cases (raw usage, stream and usage receipts), and 800 cost batch cases matched the previous host/Decimal implementation. Missing usage and large nonnegative integer counts were exercised.
- Native Evidence contract tests: 48 passed. Public host/ABI regression: 124 passed. Private targeted regression: 304 passed (93 response/stream, 106 cost/metrics, 105 host/executor).
- ABI tests cover deterministic timing, lazy iteration, [DONE], callback read/clock failures, malformed frames, redacted terminal failure, and a 2 MB event.
- No new dependency crates or actual provider calls.

## Local timing

Two warmups and seven alternating-order samples per implementation; 2,400 generated pre-terminal events for SSE and 400 synthetic usage rows for cost. Includes the Python host and ABI overhead.

| Workload | Median ms |
|---|---:|
| Previous Python SSE | 18.7164 |
| Rust SSE via callbacks | 23.5198 |
| Previous Decimal cost | 7.5229 |
| Native individual cost calls | 24.4106 |
| Native batched cost calls | 17.6816 |

Native SSE is 25.66% slower in this fixture. Callback/GIL overhead is a plausible contributor, not an isolated measurement. Cost batching is 1.381x faster than individual native calls, but remains slower than Decimal in this fixture. No general speedup, provider latency or memory reduction is claimed. [Raw samples](sse-round-rust-measurement.json).

Only actual observed usage is counted. No receipt establishes a paid invoice, model correctness, or final acceptance.
