# Verified append-only v2 SQL prefix and aggregate ownership

Baseline: 3ebec611ddfb325ba76942a6509fdef47c23a503.

## Runtime contracts

Journal non-observing folds move validated snapshot and delta values into the patch. Observing folds retain the original event values and clone only the values required by both outputs. Both return paths move the completed patch and events into the result. Digest, limits, validation order and observer delivery remain unchanged.

Provider ordinary nonnegative integer counts use direct u64 extraction and checked u128 accumulation. Wide integers and overflowing totals retain the exact decimal-digit fallback. Negative zero, malformed counts and unknown values retain prior semantics. Cache summary borrows existing fields rather than building per-round JSON maps. Cost receipt object entries are moved, not cloned. No tariff, rounding, authorization or provider-call changes.

Native RAG candidates remain typed through duplicate detection, guard routing, budget admission and original source verification. JSON output is created only for accepted candidates. Host-owned JSON inputs use the same borrowed view, retaining validation order. Guard payloads remain JSON; the SQL and public response contract are unchanged.

## Process-owned append-only SQL

The Rust host API VerifiedPrefixIndex::new(max_index_bytes) creates a private temporary v2 SQLite index. append_and_publish takes the complete ordered manifest and current roots. Each old source is freshly revalidated under its current lexical path, canonical path, owner, caller pin and allowed roots. No published prior DB is imported. Only appended sources are parsed and inserted, including new FTS rows with their canonical rowids. Metadata, quick_check, foreign_key_check and external-content FTS integrity-check run before committing the private transaction. SQLite backup writes a complete candidate file and the existing same-format publication path publishes it.

The API rejects attachments/skipped references and changed, removed, renamed or reordered prefixes. Such inputs require a fresh build. Identical repeated manifests are supported. Failed suffix transactions preserve private and published state. If publication fails after private commit, retry the same complete manifest; the private prefix may have advanced. The API is opt-in, process-local and intended for cooperating hosts, not an adversarial OS sandbox. It does not import untrusted prior data, implement persistent reuse or general in-place delta maintenance.

Limits: private database pages bounded to a caller-selected 1 MiB–8 GiB; at most 50,000 sources and 64 MiB of retained manifest payload. These are not total disk or heap caps. Private DB, rollback journal, complete backup and published DB may coexist. Dropping the object removes the private temporary directory. Existing rusqlite backup feature is enabled; no new registry package, schema, CLI or C ABI.

## Verified prefix timing

macOS ARM64, Rust 1.98.1, locked release. 500 existing actual generated Markdown sources and 50 appended sources, 16 sections plus a title section per file. One warmup and five alternating pairs. Each append arm starts with a newly constructed private prefix outside the append timer. Both arms verify all current sources, check integrity and publish a complete index. All seven logical table sets/counts match per pair; query fixture outputs match.

| Metric | Fresh rebuild | Verified append |
|---|---:|---:|
| p50_ms | 367.681 | 183.222 |
| p95_ms | 377.427 | 194.143 |
| Published bytes | 18620416 | 18624512 |

Initial private build and publication p50: 371.868 ms. Append median improves 2.01x. Initial construction is excluded from the append comparison. Private disk overhead is not measured. [Raw data](native-v0220-verified-prefix.json).

## Full CLI timing

15 alternating measured pairs; complete response equality. The journal fixture uses one snapshot and eight deltas. Provider fixture uses ordinary counts and supplied fixture tariffs. No model/provider calls. Shared host; some p95 values increase.

| Case | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|
| journal_12000_false | 98.345 | 68.950 | 1.43x | 114.123 | 85.751 |
| journal_12000_true | 165.127 | 127.985 | 1.29x | 182.267 | 156.411 |
| journal_2000_false | 21.859 | 17.994 | 1.21x | 25.983 | 29.502 |
| journal_2000_true | 30.653 | 24.889 | 1.23x | 37.965 | 32.102 |
| provider_2000 | 16.171 | 12.727 | 1.27x | 17.131 | 17.937 |
| provider_20000 | 70.296 | 46.651 | 1.51x | 73.679 | 57.384 |

[Raw CLI data and executable pins](native-v0220-journal-provider-cli.json). Evidence executable bytes 4,596,896 to 4,597,312 (+416).

## Allocation requests

Seven alternating fresh-process pairs after one warmup, identical probe sources built against each revision. Input preparation excluded; complete result digests match. Requested Rust System allocator sizes exclude OS peak memory, allocator overhead and SQLite C allocations.

| Case | Allocation calls before / after | Reallocations before / after | Requested bytes before / after | Additional peak live bytes before / after |
|---|---:|---:|---:|---:|
| journal-quiet | 681,587 / 214,576 | 0 / 0 | 61,209,524 / 20,875,839 | 39,550,053 / 20,078,627 |
| journal-observe | 946,211 / 429,003 | 2 / 2 | 82,101,788 / 41,280,804 | 80,167,851 / 40,376,798 |
| provider-aggregate | 420,279 / 132 | 4 / 4 | 16,777,317 / 9,886 | 14,342,155 / 6,155 |

Provider aggregate peak requested live bytes fall about 2330x in this already-parsed input fixture, not total process memory. Observer output still retains events. [Raw allocator data](native-v0220-journal-provider-allocation.json).

## Typed context timing

31 alternating measured pairs after two warmups per arm, 80 actual generated sources, exact complete response equality. First run overlapped local builds. Recheck ran after macOS builds completed. The first no-guard 16KB median regressed; the recheck shows modest gains. Concurrent activity is a limitation, not proof of the cause. Both runs retained.

| Case | First before p50 ms | First after p50 ms | Recheck before p50 ms | Recheck after p50 ms | Recheck speedup |
|---|---:|---:|---:|---:|---:|
| guards_0_budget_16000 | 9.471 | 11.958 | 8.505 | 8.168 | 1.04x |
| guards_0_budget_36000 | 9.318 | 9.049 | 9.004 | 8.752 | 1.03x |
| guards_0_budget_512 | 13.362 | 12.690 | 6.570 | 6.113 | 1.07x |
| guards_1_budget_16000 | 10.226 | 9.820 | 10.212 | 9.815 | 1.04x |
| guards_1_budget_36000 | 12.466 | 12.252 | 12.272 | 12.001 | 1.02x |
| guards_1_budget_512 | 8.252 | 7.782 | 7.791 | 7.344 | 1.06x |
| guards_2_budget_16000 | 11.678 | 11.151 | 11.461 | 11.087 | 1.03x |
| guards_2_budget_36000 | 14.216 | 13.752 | 13.444 | 13.133 | 1.02x |
| guards_2_budget_512 | 9.140 | 8.620 | 9.033 | 8.576 | 1.05x |
| whole_source_chunks | 5.046 | 5.010 | 4.647 | 4.642 | 1.00x |

[First run](native-v0220-typed-context-cli.json), [recheck](native-v0220-typed-context-recheck.json). Some tail latencies regress. No broad RAG memory claim.

## Reproduction

    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --test prefix_index
    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --test prefix_index -- --ignored --nocapture
    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --test aggregate_ownership
    cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example native_comparison -- --journal-aggregate BASELINE_EVIDENCE CANDIDATE_EVIDENCE
    cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example native_comparison -- --rag-guards BASELINE_EVIDENCE CANDIDATE_EVIDENCE
    cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example allocation_probe -- journal-quiet 12000
    cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example allocation_probe -- journal-observe 12000
    cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example allocation_probe -- provider-aggregate 20000

For baseline allocation comparison copy the identical allocation_probe.rs and examples/support/aggregate.rs into a clean baseline checkout. General mutable-source SQL delta updates, persistent reuse, ranked allocation-callsite top-50 profiling and controlled clean-build duration comparisons remain deferred.

## Final release regression

Locked offline release, PROPTEST_CASES=1024. All 13 changed manifest/source/test/example files match on macOS and Windows after LF normalization.

| Platform | Evidence | Transport | Failed |
|---|---:|---:|---:|
| macOS ARM64, Rust 1.98.1 | 130 | 15 | 0 |
| Windows x64, Rust 1.94.1 (focused) | 24 | not rerun | 0 |

Total: 169 passed, zero failed. Default suites exclude manual benchmarks, which ran separately on macOS. The initial prefix check failed because SQLite PRAGMA integers were decoded as u64, unsupported by rusqlite FromSql; corrected to checked positive i64 before final validation. Linux, Ballistic and Process were not rerun. No model/provider calls.
