# Compact graph adjacency and retrieval stage profile

Baseline: `0445d0a08bc4742648c779566214504fb99b55fa`.

## Graph representation and correctness

The validator and dispatch use a flat array of integer edge IDs and one range per vertex. In contrast to separate heap-backed vectors for each vertex, adjacency rows share contiguous allocation. Ranges allow original map iteration/validation order even when a caller enables insertion-ordered JSON maps. In the ordinary sorted-map case the task index is already known; the lookup fallback preserves correctness for arbitrary map iteration order. Validation emits the same dependency order and errors. The reverse graph is filled in the validated topological order using precomputed degrees; component-local rows use the same compact representation. Distinct reachability, lexical ID ties, the sparse work bound and the bitset matrix bound remain unchanged.

For V vertices and E edges, graph storage is O(V+E), with a two-word range per vertex instead of a three-word Vec header plus per-row allocations on the measured x64 platform. The edge vector may grow geometrically; neither the matrix limit nor this representation implies a bound on total process memory. No new dependencies, ABI or trust-boundary changes.

## Release CLI measurement

Windows x64, Rust 1.94.1, two warmups per arm and 31 alternating pairs. All full response values matched. The host was shared and other builds were active; these are end-to-end CLI measurements, not isolated kernel timings.

| Workload | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|
| Chain, 12,000 | 94.30 | 87.00 | 1.08x | 128.01 | 120.88 |
| Shared-sink interleaved diamonds, 18,001 | 127.46 | 115.60 | 1.10x | 164.22 | 173.13 |
| Diamond, 3,000 | 64.05 | 61.03 | 1.05x | 85.87 | 89.88 |
| Disconnected interleaved diamonds, 18,000 | 137.64 | 123.29 | 1.12x | 188.19 | 179.60 |
| Repeated diamonds, 18,000 | 143.23 | 127.19 | 1.13x | 205.64 | 186.30 |
| Skill rank, 512 hits (unchanged runtime path) | 53.24 | 52.23 | 1.02x | 62.23 | 67.77 |
| RAG search, 640 sections (unchanged runtime path) | 195.23 | 192.36 | 1.01x | 278.37 | 277.22 |

The median improves on all five graph workloads, but two graph p95 values increase. No RAG or ranking speedup is attributed to the graph change. CLI size 5,087,232 to 5,088,768 bytes (+1,536). [Raw samples and binary pins](native-v0220-compact-comparison.json).

```sh
cargo run --release --locked --manifest-path native/evidence/Cargo.toml --example native_comparison -- --hotpaths BASELINE_EVIDENCE CANDIDATE_EVIDENCE
```

## Peak process memory

Separate nine alternating samples per arm (one warmup), Windows GetProcessMemoryInfo on a retained process handle after exit. Byte-identical output digests. The median of process peaks is reported, not allocation-only memory.

| Workload | Before WS MiB | After WS MiB | Before commit MiB | After commit MiB | Before p50 ms | After p50 ms |
|---|---:|---:|---:|---:|---:|---:|
| Binary tree, 18,000 (forest generator) | 25.46 | 24.83 | 22.13 | 21.55 | 124.19 | 125.24 |
| Chain, 18,000 | 24.36 | 24.14 | 21.04 | 20.82 | 122.23 | 115.22 |
| Disconnected diamonds, 18,000 | 26.45 | 25.21 | 23.46 | 22.30 | 139.36 | 125.80 |
| Shared-sink diamonds, 18,001 | 33.82 | 32.82 | 31.34 | 30.24 | 178.06 | 174.58 |

Memory reductions of 0.22–1.24 MiB on these workloads do not imply a universal reduction. The separate binary-tree latency is essentially unchanged. [Raw process counters](native-v0220-compact-memory.json).

## RAG stage diagnosis

The optional ignored diagnostic runs the actual retrieval helpers on 80 synthetic source files with eight sections each. It validates every reconstructed search response against the normal search response. There were 256 candidates and 45 selected hits. Twenty-one measured samples after two warmups, in-process Windows release test; source/index creation, final serialization and process launch excluded.

| Stage | p50 ms | p95 ms | Share of sum of stage medians |
|---|---:|---:|---:|
| Terms and index open | 1.29 | 2.93 | 0.8% |
| SQLite candidates | 16.05 | 18.52 | 10.2% |
| Lexical ranking and sort | 3.02 | 4.50 | 1.9% |
| Verified context assembly | 137.57 | 161.72 | 87.1% |

The assembly stage includes guard queries, diversity selection, budget checks and guarded source-byte/hash verification. The measurement does not isolate those sub-stages, so no attribution to one internal cause is made. The evidence shows that further ranking-only changes have limited end-to-end leverage on this workload. No source verification, path/identity checks, SQL guard behavior or evidence acceptance was removed. Further changes should separate guard-query cost from verified file I/O and preserve all failure behavior. [Raw diagnostic](native-v0220-rag-stage-profile.json).

```sh
cargo test --release --locked --manifest-path native/evidence/Cargo.toml --lib rag_stage_profile -- --ignored --nocapture
```

## Validation

The candidate preserves the independent closure/traversal and arbitrary label properties, validation precedence, and orchestration contracts. Focused Windows tests: 21/21; the manual RAG profile passed separately. The baseline's [earlier Windows hotpath verification](native-v0220-hotpath-verification.md) and [earlier three-platform evidence](native-v0220-blocked-verification.md) remain historical records.

Windows x64 (Rust 1.94.1), macOS ARM64 (Rust 1.98.1), and Linux x64 (Rust 1.100.0, offline Docker) each passed the full locked offline Evidence (95) and dependent Transport (13) release suites with PROPTEST_CASES=1024. The manual diagnostic is intentionally ignored by default and was separately executed on Windows. The three changed Rust files have identical SHA-256 hashes on all three platforms after newline normalization. Total regression passes: 324 (108 per platform), with zero failures. Existing Linux AtomicU64::fetch_update deprecation warnings were retained for minimum compiler compatibility. Unchanged Ballistic and Process were not rerun.

No live provider or model calls.
