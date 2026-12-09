# Indexed DAG dispatch and retrieval ranking

Baseline: `c701630435c59fd34662be6593f2537096105315`.

## Contract and proof obligations

The validator maps task IDs to sorted integer indices and preserves the original parent order. A single iterative DFS both detects cycles and emits each node after its parents; dispatch consumes that order instead of performing a second topological traversal. Invalid identifier, duplicate, unknown/self-dependency and cycle diagnostics retain the existing precedence.

If every consecutive pair in the topological order has a direct dependency edge, the order contains a directed path through every vertex. The vertex at position i reaches every subsequent vertex and cannot reach an earlier vertex, so its exact distinct descendant count is V-i-1. Additional transitive edges do not affect the answer. For general DAGs, a previously included child already contributes its complete reachable set; unioning that child's bitset again cannot add any vertex. The bounded dense and sparse fallbacks remain available.

RAG ranking lowercases its fields once. A token without an ASCII space cannot cross the field separator; multiword aliases retain the concatenated corpus check, including a zero-weight cross-field match. Property tests compare the changed ranking with the legacy normalization and weighting over multilingual and multiword inputs. Graph tests compare with an independent transitive-closure oracle under arbitrary identifier/topology permutations and check error precedence.

## Windows x64 measurement

Rust 1.94.1, two warmups and fifteen alternating samples per arm, native release CLI wall time. The machine is shared; these are workload-specific observations.

| Scenario | Before p50 (ms) | After p50 (ms) | Speedup | Before / after p95 (ms) |
|---|---:|---:|---:|---:|
| Joined DAG, 1,500 tasks | 23.78 | 17.92 | 1.33x | 27.89 / 22.77 |
| Joined DAG, 12,000 tasks | 99.83 | 58.82 | 1.70x | 123.90 / 64.61 |
| Repeated diamond DAG, 3,000 tasks | 27.51 | 22.98 | 1.20x | 36.88 / 28.21 |
| Forest, 12,000 tasks | 76.62 | 56.76 | 1.35x | 113.63 / 83.71 |

Every response matched the baseline. Evidence CLI size: 5,084,160 to 5,071,872 bytes (-12,288). Peak memory and isolated RAG ranking latency were not measured. This compares the immediate baseline, not a controlled rerun against the older v0.21.0 pre-optimization binaries.

Raw measurements: [dispatch comparison](native-v0220-dispatch-measurement.json).

```sh
cargo run --release --locked --manifest-path native/evidence/Cargo.toml --example native_comparison -- --dispatch BEFORE_EVIDENCE AFTER_EVIDENCE
```

The public checkout remains Rust-only. No dependencies, ABI versions or original standalone Cargo lockfiles were changed. A caller may opt into a shared target directory to reuse compatible compiled artifacts without changing existing default CLI paths or linking network capability into the offline core. No model or production service calls were made.

## Native release tests

The same changed Rust sources were built with locked dependencies on Windows x64 (Rust 1.94.1), macOS ARM64 (Rust 1.98.1) and Linux (local offline Docker with Rust 1.100.0). All four crate builds succeeded on each platform; property-test cases were set to 1024.

| Suite | Windows x64 | macOS ARM64 | Linux |
|---|---:|---:|---:|
| Ballistic | 19 | 19 | 19 |
| Evidence | 84 | 84 | 84 |
| Transport | 13 | 13 | 13 |
| Process | 11 | 1 | 1 |
| Total passed | 127 | 117 | 117 |
| Failed | 0 | 0 | 0 |

On macOS and Linux the Process test verifies the explicit unsupported-platform error, not a native Job lifecycle implementation. The Linux run used one shared Cargo target directory and successfully completed all four builds and suites offline. Its Evidence build reported 48 compile units and the subsequent Transport build 20; the latter still recompiled Evidence. These observations establish compatible dependency reuse, not a controlled clean-build speedup. Existing `AtomicU64::fetch_update` deprecation warnings on the newer Linux compiler remain to preserve the declared minimum compiler compatibility.
