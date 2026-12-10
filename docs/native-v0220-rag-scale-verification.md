# Bounded guard metadata, verified file substages and RAG index scale

Baseline: `e5aecabdbcc0d2297ba0f30b50a859af81da4992`.

## Guard selection and cache contract

Native search retains at most 4,096 guard metadata rows for the candidate sources inside its read snapshot, with a maximum 128-byte cached identifier. It sorts each source's rows by line. For a valid integer query line, the minimum absolute distance is among the nearest eligible neighbors on either side of the binary partition. Examining the second eligible neighbor on each side detects a tied minimum. The two eligible extremes prove that all eligible differences have representable absolute integer distances. On ties, overflow, absent query lines, malformed metadata, or an exceeded metadata bound, the original SQL path remains authoritative. The first unique selection still uses the original SQL and caches only a matching decoded ID. Thus unselected guard payloads are not eagerly decoded.

Once a cached guard is accepted into Context, its decoded value moves into the output and the cache retains a consumed marker instead of an additional copy. A previously verified/seen guard is likewise discarded from the decoded cache. A skipped guard can retain its decoded row for a later candidate. Caller-owned assembly continues to use the non-cached SQL path. Neither the source verification contract nor the byte budget, ordering, tie behavior, dependencies, schema, or ABI is changed. The guard metadata cap is not a total process memory limit.

Independent generated properties compare the ordered route with exhaustive linear distances, including self-exclusion, tied and extreme values. Separate SQL tests exercise cache movement, malformed rows, and overflow of the metadata cap. Existing source drift, digest, path and CLI regressions are retained.

## Guarded file boundary profile

Windows x64, Rust 1.94.1, release, 2 warmups and 31 alternating measured pairs per size. Temporary synthetic files, warm filesystem cache. The diagnostic times the component operations and compares the resulting bytes with the unmodified production verifier. These stage medians are not an additive decomposition or a replacement for the security contract.

| Stage | 1,024 bytes p50 ms | 90,000 bytes p50 ms |
|---|---:|---:|
| Canonicalization and root check | 0.1011 | 0.1422 |
| Initial path checks | 0.1049 | 0.1426 |
| File open | 0.0474 | 0.0726 |
| Initial handle metadata | 0.0080 | 0.0109 |
| Initial identity | 0.0055 | 0.0081 |
| Bounded read | 0.0247 | 0.0894 |
| Final handle metadata | 0.0067 | 0.0111 |
| Final handle identity | 0.0054 | 0.0081 |
| Final path and reopened identity | 0.1273 | 0.1929 |
| Source SHA-256 | 0.0023 | 0.0607 |
| **Production verified read** | **0.4599** | **0.7676** |

The path and reopen checks are material on this Windows fixture. No check was removed. These figures do not establish how much an alternative OS-level secure-open design could save. Raw samples: [file boundary profile](native-v0220-rag-file-boundary.json).

## Scale comparison

Windows x64, Rust 1.94.1, release CLI, 2 warmups and 21 alternating pairs for each search. Every complete response value matched the previous executable. Synthetic corpora have 8 procedure sections and zero, one, or three guard sections per source. A broad search retains up to 256 candidates, while the owner-filtered search selects 16 owners (176 candidates in the multi-guard fixtures). Timings include process launch, SQL, ranking, verified context assembly, and response I/O. Index creation is excluded from search timing.

| Sources | Guard sections/source | Indexed chunks | Index bytes | Baseline build ms |
|---:|---:|---:|---:|---:|
| 80 | 0 | 720 | 1,847,296 | 491.65 |
| 80 | 1 | 800 | 2,068,480 | 375.41 |
| 80 | 3 | 960 | 2,473,984 | 402.83 |
| 800 | 3 | 9,600 | 23,937,024 | 3,060.00 |
| 2,400 | 3 | 28,800 | 71,921,664 | 11,341.51 |

Build times are one observed baseline run per fixture, not a build-optimization comparison. The largest index is about 68.59 MiB.

| Sources / guards / query | p50 before ms | p50 after ms | Speedup | p95 before ms | p95 after ms |
|---|---:|---:|---:|---:|---:|
| 80 / 0 / broad | 80.63 | 81.08 | 0.99x | 87.78 | 90.02 |
| 80 / 0 / 512-byte budget | 60.77 | 60.28 | 1.01x | 68.34 | 64.67 |
| 80 / 1 / broad | 98.92 | 96.36 | 1.03x | 109.16 | 116.75 |
| 80 / 1 / 512-byte budget | 64.65 | 63.36 | 1.02x | 70.14 | 70.55 |
| 80 / 3 / broad | 113.14 | 106.06 | 1.07x | 127.10 | 112.52 |
| 80 / 3 / 512-byte budget | 91.86 | 74.57 | 1.23x | 98.58 | 83.01 |
| 800 / 3 / broad | 155.63 | 153.37 | 1.01x | 166.53 | 166.58 |
| 800 / 3 / owner-filtered | 139.03 | 123.21 | 1.13x | 150.28 | 132.85 |
| 2,400 / 3 / broad | 351.36 | 348.52 | 1.01x | 421.19 | 394.74 |
| 2,400 / 3 / owner-filtered | 247.95 | 238.77 | 1.04x | 316.96 | 296.67 |

The multi-guard, small-budget case has the largest observed median gain. The large broad search shows little improvement, and the no-guard broad median and some small-case p95 results regress. Other host workloads were active. These results do not identify the remaining large-index SQL/ranking bottleneck or establish a universal speedup. CLI size increases from 5,127,168 to 5,136,896 bytes. Raw samples and binary SHA-256: [scale comparison](native-v0220-rag-scale-comparison.json).

```sh
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example native_comparison -- --rag-scale BASELINE_EVIDENCE CANDIDATE_EVIDENCE
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib rag_file_boundary_profile -- --ignored --nocapture
```

## Process peak memory

Separate synthetic fixture, nine alternating measured pairs after one warmup per arm. Windows GetProcessMemoryInfo on a retained process handle after exit; complete output byte digests matched. The large memory case uses 2,400 sources with two guard sections per source, not the three-guard timing fixture.

| Workload / context bytes | Peak WS before MiB | After MiB | Peak commit before MiB | After MiB |
|---|---:|---:|---:|---:|
| 80 sources, no guard / 16000 | 9.66 | 9.73 | 4.25 | 4.25 |
| 80 sources, one guard / 512 | 9.84 | 9.89 | 4.43 | 4.43 |
| 80 sources, one guard / 36000 | 10.13 | 10.13 | 4.78 | 4.70 |
| 80 sources, two guards / 16000 | 10.14 | 10.26 | 4.74 | 4.79 |
| 2400 sources, two guards / 16000 | 10.97 | 11.02 | 5.62 | 5.62 |

Although accepted guard values are no longer duplicated in the cache, metadata and cache-state overhead offset the reduction at whole-process scale. The measured working-set maximum increase is 0.12 MiB; no universal memory saving is claimed. Raw data: [peak process memory](native-v0220-rag-scale-memory.json).

## Release regression

The same four changed Rust sources (including the example and diagnostics) were verified byte-for-byte by SHA-256 on Windows x64, macOS ARM64 and Linux x64. Locked offline release tests with PROPTEST_CASES=1024:

| Platform | Rust | Evidence | Transport | Failed |
|---|---|---:|---:|---:|
| Windows x64 | 1.94.1 | 102 | 13 | 0 |
| macOS ARM64 | 1.98.1 | 102 | 13 | 0 |
| Linux x64 (network-isolated Docker) | 1.100.0 | 102 | 13 | 0 |

Total: 345 passed, zero failed. Seven manual diagnostics per Evidence suite were excluded from default runs; the new file-boundary profile was separately executed successfully on Windows. Unchanged Ballistic and Process were not rerun. Existing newer-compiler atomic fetch_update deprecation warnings remain. No live model or provider calls.
