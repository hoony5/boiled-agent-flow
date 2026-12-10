# Planned lexical scoring and canonical JSON writer verification

Integration baseline: `e8b5c43400769a70b95802a1b9fa4e225030c7f9`. The initial same-process kernel comparisons used `969828c86b7bb9ba55eb43439a680841bd541cce` before the independently developed typed-ingest commit landed. The full CLI and allocation comparisons and final regression use the integrated e8b5c43 baseline and candidate.

## Scope and contracts

RAG and skill ranking reuse one request-local scoring plan. It retains sorted unique token identities and their multiplicities; fixed-width masks track title, description and body matches. At least eight distinct terms can use a multi-pattern Aho–Corasick automaton; small fields or fewer unresolved terms use the old exact word search. An overlapping scan stops after 256 occurrences and resolves any remaining terms by exact lookup. More than 64 terms or more than 4096 aggregate pattern bytes use the previous scorer. Unicode matching remains byte-exact with the same ASCII-lowercase/digit word boundary; matching UTF-8 patterns have character-boundary endpoints. Cross-field aliases retain zero weight, and repeated token weights remain distinct from the unique RAG score. Skill ranking caches technology compatibility flags for the same owner string, preserving the old lowercase ASCII word grammar. SQLite text JSON fields are parsed from borrowed valid TEXT, retaining the old row conversion on other types. No FTS schema, source verification, budget, authority, model or C ABI changes.

The canonical writer visits already sorted object entries directly and sorts borrowed entries only for unordered maps. The general sorted-key contract is preserved. Integers representable as i64/u64 write their exact retained Number display spelling without an intermediate String. Other numeric spellings still go through the old decimal/float path. The canonical byte, depth, size and non-finite-number contracts are unchanged.

Aho–Corasick 1.1.5 was already pinned transitively by regex; it becomes a direct Evidence dependency. Only the corresponding dependency entries in the Evidence and Transport lockfiles change. No new registry package or version is introduced. The independently committed typed ingestion, Prepared Statement reuse, indexed Ballistic state and SSE projection are not reimplemented here. SQL delta maintenance is not enabled.

## Kernel measurements

macOS ARM64, Rust 1.98.1, release, 21 alternating pairs after two warmups. The lexical plan is created outside the measured loop; each sample scores 512 identical hits. Independent previous scoring function and canonical writer serve as exact differential oracles.

| Tokens | Fixture | Content bytes | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---:|---|---:|---:|---:|---:|---:|---:|
| 3 | short | 59 | 0.203 | 0.174 | 1.17x | 0.204 | 0.174 |
| 3 | repetitive | 1856 | 0.370 | 0.350 | 1.06x | 0.375 | 0.351 |
| 3 | sparse | 11024 | 1.042 | 1.021 | 1.02x | 1.057 | 1.038 |
| 3 | dense | 27648 | 0.204 | 0.176 | 1.16x | 0.205 | 0.176 |
| 15 | short | 59 | 1.472 | 1.088 | 1.35x | 1.474 | 1.090 |
| 15 | repetitive | 1856 | 4.811 | 2.610 | 1.84x | 4.818 | 2.612 |
| 15 | sparse | 11024 | 15.449 | 11.132 | 1.39x | 15.468 | 11.153 |
| 15 | dense | 27648 | 2.137 | 0.876 | 2.44x | 2.144 | 0.878 |
| 33 | short | 59 | 2.997 | 2.154 | 1.39x | 3.034 | 2.168 |
| 33 | repetitive | 1856 | 11.445 | 3.245 | 3.53x | 11.458 | 3.262 |
| 33 | sparse | 11024 | 43.290 | 11.632 | 3.72x | 44.518 | 12.047 |
| 33 | dense | 27648 | 7.729 | 7.574 | 1.02x | 7.740 | 7.596 |

All 12 median comparisons improved in this fixture; the 33-token dense case was approximately unchanged. These are not whole-search measurements.

| Canonical fixture | Output bytes | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|---:|
| integers | 588891 | 3.712 | 1.481 | 2.51x | 3.966 | 1.530 |
| objects | 2014075 | 7.766 | 3.438 | 2.26x | 8.303 | 3.861 |
| mixed | 734955 | 8.207 | 7.228 | 1.14x | 8.702 | 7.720 |

Raw samples: [scoring kernel](native-v0220-query-score-kernel.json), [canonical writer](native-v0220-canonical-writer-kernel.json).

## Integrated full CLI

Compare release executable SHA-256 pins recorded in the raw receipt. The existing native comparison harness includes startup, request parsing, output encoding and process I/O. Twenty-one alternating measured pairs and two warmups per arm; every complete response value matched. Generated fixtures include duplicate terms, cross-field aliases, mixed owner names, technology constraints, Unicode and mixed numbers. Shared host; not a production provider or database latency guarantee.

| Case | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|---:|
| canonical_integers | 15.683 | 12.942 | 1.21x | 15.824 | 13.178 |
| canonical_mixed | 22.369 | 21.180 | 1.06x | 22.506 | 21.425 |
| canonical_objects | 41.006 | 36.453 | 1.12x | 41.954 | 37.961 |
| rank_dense_33 | 7.121 | 6.957 | 1.02x | 7.274 | 7.254 |
| rank_repetitive_15 | 11.214 | 8.498 | 1.32x | 11.704 | 8.824 |
| rank_short_3 | 5.053 | 4.598 | 1.10x | 5.696 | 4.738 |
| rank_sparse_33 | 29.474 | 13.146 | 2.24x | 31.118 | 13.547 |

[Raw CLI samples and binary pins](native-v0220-query-cli.json). Evidence executable bytes 4,562,480 → 4,579,600 (+17,120). No binary-size reduction or controlled clean-build speedup is claimed.

## Rust allocation requests

Seven alternating fresh-process pairs after one warmup per arm; same allocation diagnostic source built against baseline and candidate. The rank fixture has 512 already-decoded candidates and 33 tokens; the canonical fixture has 20,000 already-constructed nested objects. Warmup and fixture creation are outside the measured operation. Every result digest matched. Rust System allocator requests exclude allocator overhead, SQLite C allocations and OS process peaks. Additional requested live peak is relative to the initial live bytes; ranking consumes its pre-existing input.

| Workload | Allocation calls before / after | Reallocations before / after | Requested bytes before / after | Additional peak requested live bytes before / after |
|---|---:|---:|---:|---:|
| rank | 23,057 / 11,847 | 1,543 / 1,579 | 5,356,826 / 4,646,213 | 935,572 / 506,450 |
| canonical | 120,001 / 1 | 18 / 18 | 6,274,296 / 4,194,296 | 2,097,232 / 2,097,152 |

Canonical serialization reduces ordinary allocation requests to one output-buffer allocation; buffer growth still requires 18 reallocations. Peak live bytes are essentially unchanged. This is not a per-callsite allocation ranking or a whole-process memory reduction claim. [Raw allocation receipts](native-v0220-query-allocation.json).

## Release regression

Locked offline release, PROPTEST_CASES=1024. Scoring differential cases include Unicode/ASCII boundaries, duplicate and empty tokens, overlapping matches and the bounded occurrence fallback. Canonical writer differential cases include nested objects, exact large integers, negative zero, floats and limits. Full integrated macOS suites and Linux targeted tests passed; six runtime/manifest/lockfile pins match after LF normalization between Mac and the exact Windows-staged Linux source snapshot.

| Platform | Rust | Evidence | Transport | Failed |
|---|---|---:|---:|---:|
| macOS ARM64 | 1.98.1 | 121 | 15 | 0 |
| Linux x64, network-isolated Docker | 1.100.0 | 6 (targeted) | not rerun | 0 |

Total: 142 passed, zero failed in this revision's final runs. Manual benchmarks excluded by default and executed separately on macOS. Windows was used for source staging and the isolated Linux container, not native regression. Ballistic and Process were not rerun. Existing compiler deprecation warning remains. No live provider calls.

## Reproduction

```sh
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib planned_score_comparison -- --ignored --nocapture
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib canonical_writer_comparison -- --ignored --nocapture
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example native_comparison -- --query-hotpaths BASELINE_EVIDENCE CANDIDATE_EVIDENCE
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example allocation_probe -- rank 512
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example allocation_probe -- canonical 20000
```

For baseline allocation results, copy the identical allocation_probe source into the clean integration baseline checkout and build the same release example. No SQL delta update or ranked top-50 per-callsite profile was implemented.
