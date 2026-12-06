# Batched skill ranking and progress migration (v0.9.0)

The prior host performed many native lexical calls per candidate. One host-parameterized Rust ranking call now returns candidate indices, scores and matched terms. Host-specific job/technology policy stays in the private host, not in this source distribution. Counter/gauge/ratio projection, readiness, mission AC rollup and descendant milestone rollup are also native. Existing Python host adapters continue to authorize inputs, verify source and acceptance evidence, and perform side effects. The task completion status now requires exact acceptance and all tasks verified instead of treating a rounded 100 percent display as completion.

## Verified migration

- 45 generated ranking batches, 540 metric cases, 895 readiness cases, 90 mission progress cases and 90 milestone cases matched the previous host on the valid comparison domain.
- Dedicated native regression verifies the intentional completion fix for 30,001 acceptance IDs with one still missing, and final waypoint counting only verified leaves.
- Native Evidence tests: 24 passed; public regression: 117 passed; private targeted regression: 191 passed (56 retrieval, 62 metrics/work contract, 73 host/relay/security).
- No added Rust crates or provider calls.

## Local ranking measurement

Windows x64, 256 synthetic candidates, eight query terms, two warmups, five sequential samples per implementation. Comparison includes the host adapter and ABI transport, not SQLite retrieval, model inference or the whole agent runtime. Previous median 25.7997 ms; batched native median 3.8901 ms; 6.632x faster. These are local fixture timings; no general system-wide speedup, peak memory improvement, cross-platform behavior or real-model equivalence is claimed. The readiness and progress overheads were not individually benchmarked.

[Raw samples](projection-rust-measurement.json). The previous release's journal transport slowdown remains a separate optimization target.
