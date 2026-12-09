# Native RAG guard reuse, verified digest reuse and contention

Baseline: `e5ede48de90ab43819f74a51f85de1d503fbca69`.

## Changes and invariants

* Native search owns a stable read-only SQLite snapshot. Within that snapshot, a single batch count query classifies the guard-bearing candidate sources. A source with no eligible guard needs no individual nearest-guard query. For a source with exactly one guard, the first selected row is still returned and decoded by the original SQL query; later candidates reuse that row without copying unless it is added to the output. A hit cannot select itself. Multiple guards, extreme integer line distances and failed optimization queries retain the original SQL path and its tie/error behavior. The caller-owned assembly API never caches database guard decisions.
* Use one source-cache entry lookup and move its path and digest rather than cloning keys repeatedly. The cache is per assembly, keyed by the exact path and pinned source hash. Original guarded file reads, allowed roots, file identity, byte limits and source hash verification remain unchanged. The original implementation already read each distinct source key once; a reduction in physical file reads is not claimed.
* If a chunk covers the entire already-verified source, byte equality plus equality of the chunk digest and verified source digest proves the same SHA-256 result without recomputation. All partial chunks still hash their actual bytes; lowercase digest comparison avoids allocating a formatted hex string. Wrong chunk pins, changed source bytes and invalid spans remain rejected.
* Move SQL-owned strings, parsed JSON and final selected hits into the response. Replace temporary per-candidate vectors with an optional guard and iterator. Preserve selection order, budget accounting, guard verification and source verification.
* No Python, schema, ABI, dependencies or private runtime changes. The cache holds a decoded guard per encountered single-guard source for the request lifetime; its measured memory cost is explicitly reported below.

## Paired CLI measurement

Windows x64, Rust 1.94.1, release executables; two warmups and 31 alternating pairs per case. Each pair returns the same complete JSON value. The synthetic corpora contain 80 sources, eight procedure sections per source, and zero, one or two guard sections. The whole-source fixture has 32 single-section sources. Fixture creation is excluded; timing includes process launch, JSON and I/O. Other host workloads were active and the timing distributions include substantial outliers.

| Workload / budget bytes | p50 before ms | p50 after ms | Speedup | p95 before ms | p95 after ms |
|---|---:|---:|---:|---:|---:|
| No guard / 512 | 244.35 | 209.53 | 1.17x | 499.01 | 323.88 |
| No guard / 16000 | 1039.42 | 983.83 | 1.06x | 1255.18 | 1341.90 |
| No guard / 36000 | 571.97 | 497.43 | 1.15x | 874.04 | 916.12 |
| Single guard / 512 | 184.78 | 164.99 | 1.12x | 308.77 | 262.47 |
| Single guard / 16000 | 345.61 | 199.22 | 1.74x | 1737.89 | 1758.25 |
| Single guard / 36000 | 195.03 | 168.10 | 1.16x | 232.63 | 189.52 |
| Multiple guards / 512 | 91.45 | 88.70 | 1.03x | 102.14 | 101.25 |
| Multiple guards / 16000 | 144.85 | 148.55 | 0.98x | 300.08 | 361.96 |
| Multiple guards / 36000 | 171.22 | 170.60 | 1.00x | 206.19 | 205.23 |
| Whole source / 36000 | 86.99 | 90.64 | 0.96x | 111.19 | 271.47 |

The single-guard path improves in these median observations; the multiple-guard and whole-source cases do not demonstrate a material improvement. Several p95 measurements regress. Binary size increases from 5,089,280 to 5,127,168 bytes. No universal latency improvement is claimed.

Raw samples and binary pins: [paired CLI comparison](native-v0220-rag-guard-comparison.json).

```sh
cargo run --release --locked --manifest-path native/evidence/Cargo.toml --example native_comparison -- --rag-guards BASELINE_EVIDENCE CANDIDATE_EVIDENCE
```

## Peak process memory

Separate nine alternating pairs per case, one warmup per arm, Windows GetProcessMemoryInfo on a retained process handle after exit. Complete output byte digests matched. These are OS process peaks, not allocator-only figures.

| Workload / budget bytes | Peak WS before MiB | After MiB | Peak commit before MiB | After MiB |
|---|---:|---:|---:|---:|
| No guard / 16000 | 9.77 | 9.67 | 4.41 | 4.25 |
| Single guard / 512 | 9.54 | 9.82 | 4.23 | 4.42 |
| Single guard / 36000 | 9.94 | 10.14 | 4.54 | 4.77 |
| Multiple guards / 16000 | 10.01 | 10.14 | 4.62 | 4.73 |
| Whole source / 36000 | 6.79 | 6.77 | 1.41 | 1.27 |

Memory savings from reduced copies are not universal. Retaining guard values and lookup state is a time/space trade-off; the maximum observed working-set increase was 0.28 MiB. Raw samples: [process memory](native-v0220-rag-guard-memory.json).

## Isolated assembly comparison

The manual Rust diagnostic uses the same current verification, JSON and allocation helpers on both arms and switches only the guard index on/off within a stable SQLite snapshot. Two warmups and 31 alternating pairs. All resulting contexts match. This is a narrower comparison than the external CLI benchmark.

| Fixture / budget bytes | Guard-needed candidates | Relevant sources | p50 before ms | p50 after ms | Speedup | p95 before ms | p95 after ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| No guard / 512 | 256 | 32 | 20.161 | 2.144 | 9.40x | 27.240 | 3.226 |
| No guard / 16000 | 256 | 32 | 60.460 | 28.669 | 2.11x | 71.033 | 42.497 |
| No guard / 36000 | 256 | 32 | 67.927 | 37.626 | 1.81x | 82.628 | 73.079 |
| Single guard / 512 | 176 | 22 | 18.819 | 5.101 | 3.69x | 28.924 | 8.081 |
| Single guard / 16000 | 176 | 22 | 61.277 | 41.134 | 1.49x | 104.347 | 66.149 |
| Single guard / 36000 | 176 | 22 | 69.483 | 57.126 | 1.22x | 98.487 | 90.769 |

In the guard-free fixture, the 256 guard-needed candidates reference 32 sources with zero guards. The batch query establishes absence and eliminates individual lookups. In the single-guard fixture, 176 guard-needed candidates reference 22 sources with exactly one eligible guard each. These are candidate/source counts, not instrumented SQL execution counts. Raw samples: [guard index comparison](native-v0220-rag-guard-index.json).

## Guarded file I/O and digest cost

Separate Windows microbenchmark, 31 measured samples per arm after two warmups. Warm file-system cache, two sizes, hash operations repeated 100 times per sample and normalized per operation. The simple raw read is a diagnostic only, not a secure substitute. The full-source pin comparison is an already-verified operation, not an end-to-end verification.

| Bytes | Plain read p50 ms | Guarded read + source SHA p50 ms | Formatted SHA p50 µs | Direct lowercase hex match p50 µs |
|---:|---:|---:|---:|---:|
| 1024 | 0.1891 | 0.8874 | 0.926 | 0.791 |
| 90000 | 0.2006 | 1.0332 | 59.663 | 59.395 |

At 90,000 bytes, formatting is a negligible fraction of the full hash operation. Full-source digest reuse eliminates the extra hash of those same bytes when the source was already verified, but does not remove the original source hash or physical file-read protections. The measured guarded read includes canonical path checks, file identity, metadata and source digest; the timings do not isolate each of those suboperations. No file security checks were removed. Raw samples: [I/O and digest cost](native-v0220-rag-io-digest.json).

## Synchronized reader/writer contention

A test-only writer updates a dummy metadata value in a temporary index after the reader has acquired its candidate snapshot. A channel synchronizes the writer update with the start of context assembly. Both arms hold the same read-only transaction; only the guard index is switched. No production database or journal-mode policy is modified. Each mode has 11 alternating pairs, one warmup per arm, 24 successful writer commits including warmups. All reader results equal the reference.

| Journal | Reader assembly + commit p50 before ms | After ms | Reader p95 before ms | After ms | Writer commit p50 before ms | After ms | Writer p95 before ms | After ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| DELETE | 61.639 | 52.125 | 86.626 | 72.667 | 77.666 | 74.173 | 119.963 | 107.879 |
| WAL | 51.565 | 39.405 | 68.672 | 57.459 | 9.880 | 9.672 | 57.385 | 15.073 |

The writer's commit latency includes lock waiting and its own commit work; DELETE retains a shared-read lock until the reader commits. The WAL test permits concurrent reader/writer activity in this fixture. These small synthetic samples cannot establish production writer latency, throughput, or checkpoint performance; the p95 for 11 samples is the maximum. Raw samples: [writer contention](native-v0220-rag-writer-contention.json).

```sh
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib rag_guard -- --ignored --nocapture --test-threads=1
```

The normal regression tests include zero/single/multiple guards, self exclusion, tied distances, extreme SQLite integer-line subtraction, whole and partial chunk hashes, malformed pins, and source drift. The digest property test independently compares against the original formatted SHA-256 implementation with PROPTEST_CASES=1024.

## Release regression

Windows x64, Rust 1.94.1, locked offline release: Evidence 99 passed, 0 failed, 6 manual diagnostics ignored by the default suite; Transport 13 passed, 0 failed. All three new manual diagnostics passed separately. PROPTEST_CASES=1024. Linux and macOS were not rerun for this revision. No live model or provider requests.
