# Component-local bounded reachability

Baseline: `df166527d2ac1e29873abeac1972c9a230b17935`.

## Exactness and resource bounds

Every directed edge lies inside one weakly connected component. Consequently, the descendant count of a vertex is unchanged when calculated in its component's induced DAG. Isolated vertices have count zero. Local indices follow the restriction of the validated topological order; global identifier tie-breaking is unchanged.

For disjoint target block T, the row for vertex v is the union over its children u of ({u} intersect T) and row(u). In reverse topological order all child rows already exist. The row therefore represents exactly the descendants of v in T, excluding v itself. Summing population counts across disjoint target blocks counts every reachable vertex once. An already-set direct-child bit proves its complete contribution for that block is present, permitting the redundant union to be skipped.

For a component of n vertices and e edges, the initial sparse attempt charges one unit per popped vertex and one per inspected outgoing edge, capped at 8(n+e). Preprocessing, single-child reuse and suffix checks remain linear. If the sparse attempt exhausts this budget, discard its partial result and calculate exact counts using bitsets. When a complete matrix fits, use it; otherwise use a block width of min(64, floor(4194304/n)) words per row. Thus the matrix uses at most 32 MiB, plus linear graph and traversal storage. For n=18,001, the maximum blocked matrix is 9,216,512 bytes (about 8.79 MiB).

The bitset fallback performs O((n+e) ceil(n/64)) word work, plus component partitioning and final global ordering. For components too large to fit even one word per vertex, the direct Rust API retains exact sparse traversal; a universal bound better than quadratic for arbitrary DAGs is not claimed. The ordinary bounded request path does not increase its input limit. No runtime dependencies, ABI or external authority changed.

## Validation

The direct tests use independent transitive closure and per-source traversal oracles over arbitrarily labeled DAGs, including forced one-word and two-word blocks, a forced sparse-budget exhaustion case and the zero-width fallback. Public dispatch also compares 17,000-vertex interleaved components, with and without a shared terminal vertex, against a closed-form descendant-count oracle. The initial focused suite passed with PROPTEST_CASES=1024. A separate public regression for the large interleaved cases also passed.

## First CLI comparison

Windows x64, release binaries; two warmups and seven alternating calls per arm. Other task-owned builds were active. Every output matched the baseline. Process peak working set is the operating system's whole-process counter, measured on a retained process handle, rather than the allocated bitset matrix alone.

| Workload | Before p50 ms | After p50 ms | Speedup | Median peak working set before / after MiB |
|---|---:|---:|---:|---:|
| Two disconnected interleaved diamond chains, 18,000 | 449.88 | 145.27 | 3.10x | 26.72 / 27.01 |
| Interleaved diamonds with shared sink, 18,001 | 394.88 | 121.52 | 3.25x | 26.76 / 35.15 |
| Repeated diamonds, 18,000 | 89.01 | 88.59 | 1.00x | 26.73 / 26.96 |
| Dense diamonds, 3,000 | 58.16 | 50.17 | 1.16x | 9.75 / 8.92 |
| Chain, 12,000 | 98.96 | 96.56 | 1.02x | 18.43 / 18.45 |

The shared-sink workload trades about 8.39 MiB of peak process memory for reduced traversal time. The matrix budget is not a guarantee that the whole process remains below 32 MiB. Results are local observations, not a universal improvement guarantee.

Raw measurements, binary hashes, and result digests: [measurement](native-v0220-blocked-measurement.json).

```sh
cargo run --release --locked --manifest-path native/evidence/Cargo.toml --example native_comparison -- --blocked BEFORE_EVIDENCE AFTER_EVIDENCE
```

## Recheck after task-owned builds finished

Two warmups and seven alternating measured native CLI calls per arm, using the same baseline and candidate binaries. All response values matched. The host may still have other unrelated workloads.

| Workload | Before p50 ms | After p50 ms | Speedup | Before / after p95 ms |
|---|---:|---:|---:|---:|
| Disconnected interleaved diamonds, 18,000 | 335.92 | 79.88 | 4.21x | 369.73 / 90.97 |
| Interleaved diamonds with shared sink, 18,001 | 357.20 | 109.53 | 3.26x | 382.00 / 133.04 |
| Repeated diamonds, 18,000 | 87.68 | 78.73 | 1.11x | 108.39 / 100.51 |
| Dense diamonds, 3,000 | 24.68 | 22.72 | 1.09x | 26.38 / 29.76 |
| Chain, 12,000 | 54.36 | 41.79 | 1.30x | 58.47 / 55.88 |

The dense case's p95 increased despite the improved median. Peak working set was measured in the first comparison, not this recheck.

## Release verification

The three modified Rust files match on Windows x64, Linux x64 (offline Docker), and macOS ARM64 after newline normalization. Evidence and its dependent Transport crate passed locked offline release builds and all tests with PROPTEST_CASES=1024 on each platform.

| Suite | Windows (1.94.1) | Linux (1.100.0) | macOS (1.98.1) |
|---|---:|---:|---:|
| Evidence | 94 | 94 | 94 |
| Transport | 13 | 13 | 13 |
| Total passed | 107 | 107 | 107 |
| Failed | 0 | 0 | 0 |

Ballistic and Process are unchanged and were not rebuilt in this pass. Earlier whole-repository validation is recorded separately. No live model/provider requests were made.
