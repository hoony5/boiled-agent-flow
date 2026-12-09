# Sparse reachability suffix reuse

Baseline: `c0f5e30f23ca3783c8faaac045335cf0343f5701`.

## Exact count invariant

For vertex v, let r(v) be its topological position, c(v) its exact distinct-descendant count, and e(v) the maximum topological position reachable from v, including v itself. In reverse topological order, e(v) is the maximum e(child), or r(v) for a leaf.

Every descendant of a direct child j lies strictly after r(j) and at or before e(v). If c(j) = e(v) - r(j), cardinality equals the entire available interval: every vertex in [r(j), e(v)] is reachable through j. Among such children, the earliest r(j) gives the largest proven suffix. Count this suffix once and traverse only descendants before its start. No path from the suffix can lead back into the prefix. If no such child exists, exact sparse traversal remains the fallback. Single-child counting and the dense/unique-path fast paths remain unchanged.

This adds two linear-sized index arrays, not a transitive-closure matrix. Worst-case arbitrary-graph traversal is not eliminated.

JSON input parsing uses the existing map entry API to reject duplicate decoded keys before evaluating their values, without a second map lookup. Canonical number handling, byte limits and the trust boundary remain intact.

## Verification and measurement

- Direct Evidence tests: 24 passed, with `PROPTEST_CASES=4096`, including the independent transitive-closure oracle and an explicit interleaved-unrelated-vertex counterexample.
- Release CLI output: matched the baseline and the independent expected lexical ordering on every measured call.
- Windows process memory: GetProcessMemoryInfo on the retained process handle after exit; PeakWorkingSetSize and PeakPagefileUsage. Values cover the whole CLI process rather than allocator-only memory. Measurement harness is external to the repository.

First comparison: three warmups, nine alternating measured calls per arm. Other builds were active; these are shared-host observations, not isolated CPU benchmarks.

| Scenario | Before p50 (ms) | After p50 (ms) | Speedup | Median peak working set before / after (MiB) |
|---|---:|---:|---:|---:|
| Repeated sparse diamonds, 18,000 | 789.31 | 332.05 | 2.38x | 26.73 / 26.75 |
| Single diamond and long tail, 18,000 | 223.56 | 166.62 | 1.34x | 26.38 / 26.40 |
| Dense diamonds, 3,000 | 68.01 | 66.68 | 1.02x | 9.77 / 9.75 |
| Chain, 12,000 | 171.60 | 159.80 | 1.07x | 18.45 / 18.43 |

Memory is essentially unchanged in these workloads. Dense-case p95 increased in the first run (110.73 to 150.03 ms). Evidence executable size increased by 1,024 bytes. This is a comparison with the immediate hardened baseline, not a controlled comparison with the pre-hardening revision.

Raw samples, peak process memory, result digests and binary hashes: [measurement](native-v0220-poteto-next-measurement.json).

## Isolated calculation-kernel experiment

The exact old and new sparse functions were extracted from the repository and compiled together with rustc 1.94.1, opt-level 3. Two warmups and five alternating measured calls per arm, with identical adjacency and topological order. Every descendant-count vector matched.

| Scenario | Before p50 (ms) | After p50 (ms) | Speedup |
|---|---:|---:|---:|
| Repeated diamonds, 18,000 | 377.3042 | 0.5331 | 707.76x |
| 9,000 connected diamond vertices interleaved with 9,000 isolated vertices | 91.6655 | 102.3894 | 0.90x |

The fallback experiment exposes about 11.7% additional kernel latency when the contiguous suffix is not established. The shortcut is retained for the large valid speedup in repeated connected diamonds. This does not establish a universal 100x improvement, and the isolated-kernel timings must not be substituted for CLI latency.

No live providers, model calls, ABI revisions or external dependency changes.

## Post-build CLI recheck

After all task-owned builds and tests had finished, the existing native comparison executable ran two warmups and seven alternating measured calls per arm. Every response matched. This is still a shared host, not a dedicated benchmark machine.

| Scenario | Before p50 (ms) | After p50 (ms) | Speedup | Before / after p95 (ms) |
|---|---:|---:|---:|---:|
| Repeated sparse diamonds, 18,000 | 515.83 | 67.32 | 7.66x | 535.70 / 107.39 |
| Single diamond and long tail, 18,000 | 76.75 | 62.54 | 1.23x | 93.53 / 87.41 |
| Dense diamonds, 3,000 | 25.23 | 22.24 | 1.13x | 30.17 / 27.02 |
| Chain, 12,000 | 58.96 | 51.73 | 1.14x | 61.67 / 55.83 |

The recheck uses the same immediate baseline and candidate binaries as the first measurement. Memory was measured during the first comparison, not this recheck.

```sh
cargo run --release --locked --manifest-path native/evidence/Cargo.toml --example native_comparison -- --poteto BEFORE_EVIDENCE AFTER_EVIDENCE
```

## Three-platform release verification

The modified Rust sources matched after newline normalization on all three platforms. Each of the four top-level crates passed its locked offline release build and tests with `PROPTEST_CASES=1024`; the direct Evidence suite was additionally run with 4096 cases.

| Suite | Windows x64, Rust 1.94.1 | Linux x64, Rust 1.100.0 | macOS ARM64, Rust 1.98.1 |
|---|---:|---:|---:|
| Ballistic | 20 | 20 | 20 |
| Evidence | 91 | 91 | 91 |
| Transport | 13 | 13 | 13 |
| Process | 12 | 2 | 2 |
| Total passed | 136 | 126 | 126 |
| Failed | 0 | 0 | 0 |

Linux ran inside an offline local Docker container. On Linux and macOS the Process suite covers the explicit unsupported-platform boundary and ambiguous-input rejection, not Windows Job execution. Existing deprecation warnings on newer compilers do not change the minimum supported compiler contract. The previous revision's pending platform verification is superseded by this full verification of its corrected successor.
