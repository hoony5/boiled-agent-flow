# Poteto boundary and sparse-dispatch correction

Baseline: `5c410c3f4aa2ae4a8122d378d6fbcdf062d6ff93`.

## Actual regression probes

The original seven ambiguous/invalid inputs were run against both the saved baseline release CLI and the rebuilt candidate CLI. The baseline accepted each request (exit 0); the candidate rejected each (exit 2).

| ID | Input boundary | Candidate error |
|---|---|---|
| PT-01 | Journal verification, duplicate sequence key | invalid_event_record |
| PT-02 | Journal fold, duplicate sequence key | invalid_event_record |
| PT-03 | Fencing seal, duplicate task key | relay_fence_ticket_integrity_invalid |
| PT-04 | Evidence request, duplicate operation key | invalid_json: duplicate_json_field |
| PT-05 | Pinned QA rubric, duplicate case key | qa_rubric_contract_invalid |
| PT-06 | Legacy window, negative duration | invalid_duration_bounds |
| PT-07 | Legacy window, inverted duration | invalid_duration_bounds |

The same input parser is reused in the related Ballistic and Process byte boundaries, Evidence lock/read ABI, journal append and raw fold, fencing current-ticket verification, and paired manifests. Tests cover escaped equivalent keys, nested fields, unchanged original-byte hashing, original number representation and a request above the canonical codec's 10MB cap. The four top-level crate lockfiles add only the local parser package, retaining all external dependency versions and ABI versions. The canonical codec still normalizes finite binary64 values and enforces its original bounds; ordinary requests retain their existing serde_json number representation and domain-specific numeric validation. Best-effort diagnostic log parsing remains distinct from acceptance.

The legacy window validates every input interval before computation, including known bounds when another upper bound is null. It also rejects an output inversion caused by mixed integer/float rounding. Valid fractional inputs and exact integer comparisons remain supported.

## PT-08: exact sparse descendant reuse

In a DAG, a vertex with one direct successor has exactly that successor and all its descendants as its own descendants. Thus its count is one plus the successor's already calculated count in reverse topological order. Vertices with no successors have count zero; vertices with several successors still require distinct reachable-vertex traversal. This preserves exact descendant counts, tie-breaking and linear auxiliary storage; it is not a universal linear-time bound for arbitrary DAGs.

The sparse implementation is exercised directly by a property test against independent transitive closure with arbitrarily ordered labels. A separate 18,000-node public dispatch regression covers a diamond followed by a long chain. The exploratory isolated computation-kernel experiment was not an end-to-end performance measurement.

## Native CLI measurement

Windows x64, release binaries, Rust 1.94.1. Two warmups and seven alternating measured calls per arm; CLI process start, request parsing, computation and result transfer are included. All returned values matched. The host was shared with other builds.

| Scenario | Before p50 (ms) | After p50 (ms) | Speedup | Before / after p95 (ms) |
|---|---:|---:|---:|---:|
| Sparse diamond and long tail, 18,000 | 1100.99 | 81.31 | 13.54x | 1126.00 / 115.89 |
| Repeated sparse diamonds, 18,000 | 1129.91 | 517.34 | 2.18x | 1195.73 / 540.98 |
| Dense diamonds, 3,000 | 27.58 | 26.51 | 1.04x | 29.87 / 29.37 |
| Chain, 12,000 | 53.79 | 58.33 | 0.92x | 58.07 / 63.16 |

The measured chain median increased by about 8.4%. This comparison includes stricter input validation and concurrent host load; it does not isolate the cost of parsing. The boundary checks are retained. Peak memory was not measured; no live provider or model requests were made.

A separate chain-only recheck after the release suites completed used three warmups and fifteen alternating calls per arm: p50 68.52 to 72.61 ms (about 6.0% slower), p95 86.02 to 81.47 ms. All responses matched. The median cost remains visible; it is not justified to claim a universal speedup.

Raw samples and matching result digests: [measurement](native-v0220-poteto-measurement.json).

```sh
cargo run --release --locked --manifest-path native/evidence/Cargo.toml --example native_comparison -- --poteto BEFORE_EVIDENCE AFTER_EVIDENCE
```

## Release verification

Windows x64: all four top-level crates rebuilt with locked offline dependencies. With `PROPTEST_CASES=1024`, Ballistic passed 20 tests, Evidence 90, Process 12 and Transport 13 (135 total, zero failures). All seven original CLI counterexamples were rerun against the actual release binaries. The shared parser is compiled and exercised through its consumers; no separate interpreter or external package was added.

Linux and macOS are not reverified for this change. Earlier three-platform results describe the preceding revision, not this correction.
