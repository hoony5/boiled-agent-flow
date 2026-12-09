# Topological bitset pruning and lexical scoring reuse

Baseline: `73cd1c917c18d23430f5abdb03564b692db285d0`.

## Correctness and resource contracts

Assign every vertex its position in the validated topological order. For any directed edge from v to u, rank(v) < rank(u). In a block of target ranks [L, U), a source of rank >= U-1 has no descendant within the block. An edge to a child of rank >= U cannot contribute any target bit. A child row is zero in every word strictly before the child's rank. These facts permit skipping later source rows, out-of-range edges and earlier words without changing the union of exact reachable targets. The final target rank U-1 contributes its own bit, but needs no child row. Row storage and target bits use the same topological coordinates; counts are written back to original vertex IDs. The original lexical ID tie-break is unchanged. The matrix allocation remains bounded by 32 MiB plus linear graph/rank/traversal storage; this is not a process-memory cap.

Lexical scoring normalizes title, description and content once per hit and reuses matching weights. A multiword alias may match only the concatenated corpus; such a match retains zero weight. Unique terms are returned in lexical order. RAG counts unique terms once; skill ranking continues to count the weight of repeated input tokens. Stable ordering and host-supplied vocabulary/penalty semantics are preserved. No authorization, transport, ABI or dependency change.

## Measured CLI latency

Windows x64, Rust 1.94.1, release binaries, identical requests, two warmups per arm and 31 alternating paired samples per arm. Full CLI latency includes process launch, JSON decoding/encoding and I/O; this is not an isolated kernel benchmark. All outputs matched the baseline. The host is shared and unrelated work may affect timings.

| Workload | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|
| Shared-sink interleaved diamonds, 18,001 | 138.81 | 118.45 | 1.17x | 150.02 | 136.28 |
| Disconnected interleaved diamonds, 18,000 | 105.69 | 105.04 | 1.01x | 118.76 | 118.61 |
| Repeated diamonds, 18,000 | 87.22 | 89.22 | 0.98x | 106.87 | 107.23 |
| Diamond DAG, 3,000 | 52.88 | 53.11 | 1.00x | 56.21 | 56.70 |
| Chain, 12,000 | 73.09 | 72.77 | 1.00x | 82.37 | 84.90 |
| Skill ranking, 512 hits | 55.44 | 54.71 | 1.01x | 65.33 | 64.19 |
| RAG search, 80 sources / 640 sections | 153.18 | 159.20 | 0.96x | 352.32 | 223.89 |

The shared-sink workload improves by about 14.7% in median latency. The previously reported diamond p95 regression is not reproduced at that magnitude; this comparison is against the current bounded-dispatch baseline, not the earlier pre-blocking binary. The skill-rank and RAG measurements do not establish a material latency gain. The RAG median is 3.9% slower and its p95 is lower; the p95 difference is not attributed to a causal optimization without more controlled measurements. The lexical change removes duplicate normalization/scanning and retains exact scoring; no broad ranking speedup is claimed. The CLI shrank from 5,088,768 to 5,087,232 bytes.

Raw data and binary SHA-256 pins: [CLI comparison](native-v0220-hotpath-measurement.json).

```sh
cargo run --release --locked --manifest-path native/evidence/Cargo.toml --example native_comparison -- --hotpaths BASELINE_EVIDENCE CANDIDATE_EVIDENCE
```

## Peak process memory

Separate Windows measurement, nine alternating samples per arm, one warmup per arm. GetProcessMemoryInfo on a retained process handle after exit, using identical inputs and checking byte-identical output digests. Median of the process peaks, not allocator-only consumption.

| Workload | Before peak WS MiB | After peak WS MiB | Before peak commit MiB | After peak commit MiB |
|---|---:|---:|---:|---:|
| Shared-sink diamonds, 18,001 | 34.64 | 33.83 | 31.35 | 31.30 |
| Disconnected diamonds, 18,000 | 26.46 | 26.44 | 23.46 | 23.46 |
| Shared-sink diamonds, 1,001 | 5.95 | 5.95 | 2.12 | 2.13 |

Raw data: [Windows process memory](native-v0220-hotpath-memory.json). The two large cases use the same graph topology as the CLI comparison; the small case exercises the dense-matrix path. This does not establish a universal memory reduction.

## Validation

Focused Windows locked offline release tests passed: 22/22 (library, dispatch properties, retrieval properties, projection contracts) with PROPTEST_CASES=1024. Tests include independent closure/traversal oracles, arbitrary topological labels, forced blocked fallback, legacy multilingual matching/weighting and repeated-token/multiword alias contracts.

The complete Windows locked offline release suites also passed: Evidence 95/95 and dependent Transport 13/13 (108 total, 0 failed), with PROPTEST_CASES=1024. Unchanged Ballistic and Process were not rerun. No live model or provider calls. Previous three-platform verification applies to its recorded source revisions, not automatically to this candidate; this revision was newly verified on Windows only.
