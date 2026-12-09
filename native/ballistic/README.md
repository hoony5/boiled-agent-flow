# Ballistic native kernel (v0.5.0)

Rust 1.85+ source; build with Cargo.lock. The CLI and C ABI use the same implementation. Runtime does not launch Python, subprocesses, agents or model providers. Rust dependencies (serde, serde_json and sha2 and their locked dependencies) are linked into the output. See Cargo.lock for exact versions.

~~~sh
cargo build --release --locked --manifest-path native/ballistic/Cargo.toml
cargo test --locked --manifest-path native/ballistic/Cargo.toml
~~~

Pass a single JSON document on stdin, for example:

~~~json
{"op":"compare","tasks":{"a":{"duration":{"lower":2000,"upper":3000}},"b":{"duration":{"lower":3000,"upper":5000}},"c":{"duration":{"lower":1000,"upper":2000},"depends_on":["a","b"]}},"max_workers":2,"node_budget":20000}
~~~

For this conditional example, one lane yields 6000–10000 ms and up to two lanes 4000–7000 ms. On Windows use PowerShell `Get-Content -Raw request.json | & .\native\ballistic\target\release\boiled-ballistic.exe`; on Unix use `native/ballistic/target/release/boiled-ballistic < request.json`.

## Requests

- `tasks`: object keyed by nonempty task ID. Each task has `duration:{lower,upper}` (unsigned integer milliseconds; upper may be null), optional `depends_on` array and optional `held` boolean.
- `serialization_edges`: optional array of [before,after] pairs.
- `replay`: tasks plus events, each {seq,at_ms,updates,source_digest?}; updates map task IDs to {status,attempts,enabled}. Optional as_of_ms.
- `project`: tasks, replay snapshot {tasks,seq,at_ms,clock_reliable,source_digest} and optional as_of_ms. Snapshot task values have status, attempts, enabled, started_ms, finished_ms, interrupted.
- `schedule`, `compare`: tasks, max_workers; optional node_budget (0..50000, absent means heuristic).
- `remaining`: tasks, replay snapshot, max_workers, optional as_of_ms.
- `fit`: training, holdout, cohort, optional target_per_mille. Samples contain run_id, task_id, cohort, source_sha256, declared bounds, observed_ms.
- Optional `empirical:true` on fit requires target_per_mille (1..999) and measurement_resolution_ms. All samples must refer to the same task and declared bounds, with disjoint run/source identities across training and holdout. The lower training median and ranked absolute residuals plus measurement resolution determine a candidate interval; the holdout only evaluates it. A candidate is not a statistical guarantee, plan revision or execution authorization. Insufficient rank evidence produces no candidate.
- `adjusted`: bounds and correction (null or {lower_expansion_ms,upper_expansion_ms}).

Requests are limited to 64 MiB. Invalid inputs, overflow, graph cycles and unsupported operations fail closed. The result is an envelope with ok and result or error. No execution or acceptance authority is granted.

The shared internal JSON parser rejects duplicate decoded object keys before typed request decoding. Legacy numeric `window` requests preserve valid integer and floating-point inputs, but every duration and parent-finish interval must have a finite nonnegative lower bound and a null or finite upper bound not below it. A known invalid bound is rejected even if another bound is unknown. Mixed numeric rounding must not produce an inverted result interval.

Lane selection preserves the exact earliest-start and lowest-lane-index tie-break. For 64 or more effective lanes, a minimum segment tree finds and updates an eligible lane in O(log W) time rather than scanning W lanes per task; smaller schedules retain the direct scan. This is an algorithmic bound for lane selection only, not an end-to-end scheduling speedup guarantee.

The C ABI exposes ballistic_abi_version, ballistic_run and ballistic_free; see Rust safety documentation. Rust consumers link boiled-ballistic directly. Verify any loaded native binary. The former interpreter adapter is not distributed in v0.22.0.

Run the native CPU workload with cargo run --release --locked --manifest-path native/ballistic/Cargo.toml --example workload (append -- --ranked for ranked calibration).
