# Native dispatch, adaptive routing and worker observation (v0.18.0)

The existing Rust evidence kernel replaces the private host's distinct-descendant DAG priority, actor occupancy, legacy and failure-cause model routing, worker log diagnostics and observed token aggregation. The same host retains actual execution and approval, model catalog, dependency and resource admission, OS process handles and tree termination, log identity/size checks, receipts, writer transaction and independent QA.

The priority implementation performs reverse-topological dense bitset union, with a 32 MiB bitset working-set budget and exact sparse traversal fallback. This is an internal algorithm-selection budget, not a new task-count or execution limit. The worker log ABI accepts an actual borrowed byte span and returns only operational metadata and SHA. There is no extra 64 MiB JSON-request log limit for this ABI. Log parsing is best-effort JSONL; malformed JSON, nonfinite values, Unicode edge cases and unsupported provider formats are not an authenticity proof. Actual provider receipt and QA remain independent.

## Local differential verification (Windows x64)

Against the previous private v0.17.0 host, using deterministic seed 1818:
- 200 generated DAG priority cases and 200 occupancy cases matched.
- 84 legacy ladder cases and 2,160 cause/effort combinations matched, including invalid counters, invalid causes, unknown models, historical model alias and arbitrary large attempt integers.
- 300 generated worker-log fixtures matched both diagnostics and usage outputs, including missing/invalid counters, policy errors, known skill omission notices and incomplete turns.
- Byte-exact SHA/diagnostics for a malformed UTF-8 fixture matched the previous host.
- A 68,157,538-byte synthetic log was processed via the real borrowed ABI with correct SHA and observed counter; this is not a peak-memory measurement.
- Native tests cover long DAGs, diamond reachability, unknown occupancy, route causes, known notices and pending-review exit status.

## Regression gates

- Native Evidence: 57 passed; Transport: 4 passed.
- Public host/ABI regression: 150 passed.
- Private targeted dispatch/organization: 104 passed; adaptive routing: 79 passed; worker observation/supervisor and fixture execution: 116 passed.
- 510 test executions passed in the selected suites. Production HTTP and model calls were blocked in the private regression harness. This is not a complete private repository-wide test or cross-platform certification.

## Local timings

Two warmups and seven alternating-order samples per arm, including Python host/ABI overhead. Priority workload: chain of 1,800 nodes; log workload: 6,000 synthetic log lines. The previous host and native results were compared before measuring.

| Workload | Previous median ms | Native median ms | Ratio |
|---|---:|---:|---:|
| DAG priority | 397.6763 | 10.2324 | 38.864x |
| Worker log diagnostics | 55.5117 | 9.1278 | 6.082x |

[Raw samples](orchestration-rust-measurement.json). No provider calls or charges. These local measurements do not establish general scheduling throughput, actual model quality, memory savings, cross-platform behavior or whole-agent speedup. Other process management and Python orchestration remain in the host.
