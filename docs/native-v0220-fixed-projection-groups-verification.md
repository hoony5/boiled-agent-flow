# Fixed SSE projection, compact facet decoding and verified attachment groups

Baseline: 8f4bc0a2f0bd7e51e5d77b7c97ce38d21e56fe20.

## Runtime contracts

The shared bounded JSON parser adds canonical_fields, a fixed top-level projection with borrowed ordinary UTF-8 string values and owned fallback for escaped strings or non-string values. Selected-key duplication is tracked directly in the fields. Unselected fields and discarded nested objects use eight inline decoded-key slots with a BTreeSet fallback, maintaining the original strict grammar, duplicate-key rejection, number canonicalization, depth and byte limits. The older canonical_projected and full parse APIs remain available. SSE consumes the projected fields before reusing its frame buffer, without allocating a top-level Value::Object or selected-key strings. The complete response object is still decoded and retained as required. Failure-before-deduplication, completion, clock, DONE, redaction and the public Frames::next/C ABI behavior are unchanged.

Native RAG SQL rows decode canonical writer-produced facets as typed FacetMatch collections. A streaming exact-serialization comparison proves the encoded representation is the same; any noncanonical or unsupported shape falls back to the original serde_json Value decoder, including duplicate keys, unusual numeric spellings and arbitrary older/host-owned JSON values. Guard predicates are evaluated from the typed collection and the original JSON is materialized only for an accepted row or the public candidate API. Original SQL decode order and source verification remain intact. Markdown borrows heading text while identifying marks, owns headings only in final chunks, reserves known offset-array sizes, and streams the original chunk-ID hash input. Existing generated old-chunk comparisons preserve offsets, Unicode, fenced sections, facets and IDs.

Journal full-object materialization remains unchanged. It is not removed merely by optimizing discarded-object duplicate-key tracking. The already-parsed or retained output object allocations need a separate design and measurement.

## Verified attachment groups and storage maintenance

The opt-in Rust host method replace_manifest_and_publish treats each main source and its ordered, explicitly declared attachments as one group. Each group in the reusable prefix is freshly validated under the current source pins, canonical paths, owner, attachment tree, allowed roots and reference kinds. A changed main or attachment, deletion or reorder replaces that group and the remaining suffix. Cumulative document/chunk statistics define the preserved SQL boundaries; source IDs and chunk rowids match a fresh ordered v2 build. FTS deletion uses old content before removing canonical rows. Both the old append_and_publish and replace_suffix_and_publish APIs remain main-source-only. The opt-in method accepts at most 50,000 combined main/reference/script files and requires supported, readable, parseable attachments; unsupported/skipped/unparseable attachments fail closed rather than adopting the ordinary fresh builder skipped-reference behavior. No public DB is imported as authority.

Checkpoint receipts with attachments use verified-prefix-checkpoint.v2; main-only receipts retain v1 encoding. The reader checks either format under the same independently trusted receipt digest and producer identity, revalidates every current file, and compares the authenticated private DB documents and group row boundaries. The database schema and existing v1/v2 readers remain unchanged. No persisted unauthenticated cache, remote attestation or new ABI. Host receipt authentication and generation policy remain the host responsibility.

storage reports private SQLite page_count/page_size/freelist_count. compact_and_publish verifies the entire current manifest (including attachments), optimizes FTS, runs VACUUM and reapplies the page budget and all existing integrity checks before publishing a complete backup. Explicit integer primary keys retain chunk rowids. This operation does not import or modify arbitrary public indexes. Temporary disk headroom is required, and the page cap is not a cap on SQLite transient files or whole-process memory. Failed maintenance cannot publish a partial backup; private physical layout can change even if publication fails. The caller chooses when compaction is worth its cost.

## SSE and Markdown CLI timing

macOS ARM64, Rust 1.98.1, locked release. Fifteen alternating pairs per condition, two warmups; every complete result matched the baseline. The measured candidate precedes only the later attachment-group changes; the measured SSE, facet, Markdown and diagnostic code is unchanged. This measures CLI startup, decode, processing and output, not a network/provider service. The exact measured binary digests are retained.

| Case | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|
| markdown_1000 | 20.880 | 20.738 | 1.01x | 21.529 | 20.844 |
| sse_20000_sparse_false_ignored_false | 16.075 | 12.149 | 1.32x | 16.326 | 12.301 |
| sse_20000_sparse_false_ignored_true | 24.412 | 18.504 | 1.32x | 24.808 | 18.649 |
| sse_20000_sparse_true_ignored_false | 17.630 | 13.478 | 1.31x | 18.980 | 14.719 |
| sse_2000_sparse_false_ignored_false | 3.880 | 3.385 | 1.15x | 7.122 | 4.290 |

[Raw CLI samples](native-v0220-fixed-projection-cli.json).

## Rust allocation measurements

Seven alternating fresh-process pairs after one warmup, same diagnostic source compiled against baseline and candidate. Actual generated Markdown and SSE fixtures. For RAG, a shared temporary source path makes result digests comparable. Every output digest matches. Rust System allocator requested sizes exclude allocator metadata, SQLite C allocations and whole-process peaks. Input preparation is excluded. The measured candidate precedes only the attachment-group extension.

| Fixture | Allocation calls before / after | Reallocation calls before / after | Requested bytes before / after | Additional peak requested live bytes before / after |
|---|---:|---:|---:|---:|
| dense | 700,050 / 100,046 | 1 / 1 | 68,928,211 / 627,549 | 102,612 / 101,929 |
| sparse | 700,056 / 100,052 | 1 / 1 | 78,048,981 / 9,748,319 | 6,489,306 / 6,488,623 |
| negative | 700,050 / 100,046 | 1 / 1 | 69,028,210 / 727,548 | 102,613 / 101,930 |
| parse | 72,044 / 69,044 | 2,048 / 28 | 8,014,406 / 7,499,122 | 4,999,765 / 4,999,765 |
| rag-search | 26,912 / 21,080 | 577 / 577 | 2,996,016 / 2,735,680 | 1,383,956 / 1,057,710 |
| journal-quiet | 214,576 / 214,576 | 0 / 0 | 20,875,839 / 20,875,839 | 20,078,627 / 20,078,627 |

Dense SSE cumulative requests fall 109.8x; the additional live peak is essentially unchanged. Remaining ordinary integer representation allocates strings under arbitrary precision, so this does not establish a zero-allocation SSE path. RAG additional live peak falls 23.6%, and Markdown reallocations decrease 2048 to 28. Journal quiet replay is unchanged. [Raw allocator receipts](native-v0220-fixed-projection-allocation.json).

## RAG CLI timing

31 alternating pairs per condition, two warmups per arm, actual generated sources. Complete response equality. Median differences are small and some tails regress; no broad latency improvement is claimed.

| Case | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|
| guards_0_budget_16000 | 7.788 | 7.782 | 1.00x | 7.909 | 7.940 |
| guards_0_budget_36000 | 8.499 | 8.547 | 0.99x | 8.639 | 8.628 |
| guards_0_budget_512 | 6.014 | 5.900 | 1.02x | 6.114 | 6.007 |
| guards_1_budget_16000 | 9.663 | 9.644 | 1.00x | 10.237 | 9.900 |
| guards_1_budget_36000 | 11.742 | 11.803 | 0.99x | 12.660 | 12.575 |
| guards_1_budget_512 | 7.180 | 7.121 | 1.01x | 7.287 | 7.237 |
| guards_2_budget_16000 | 11.040 | 10.955 | 1.01x | 12.241 | 13.448 |
| guards_2_budget_36000 | 12.945 | 12.988 | 1.00x | 13.055 | 13.159 |
| guards_2_budget_512 | 8.359 | 8.338 | 1.00x | 8.488 | 8.460 |
| whole_source_chunks | 4.594 | 4.622 | 0.99x | 5.336 | 5.269 |

[Raw RAG CLI samples](native-v0220-typed-facets-cli.json).

## Attachment-group suffix comparison

Five alternating pairs after one warmup; 300 main files, 300 reference files, 290 unchanged groups. One late reference changes. Both arms freshly validate current inputs, run integrity checks and publish a complete v2 index. Initial private construction excluded. All seven logical table sets and counts match per pair, and complete query fixture responses match.

| Metric | Fresh rebuild | Verified group suffix |
|---|---:|---:|
| p50_ms | 212.249 | 103.429 |
| p95_ms | 224.162 | 105.722 |

Median speedup 2.05x. [Raw group samples](native-v0220-attachment-groups.json).

## Storage compaction

Single observation, 500 main sources reduced to 100. All logical tables/counts and searches match a fresh v2 rebuild. The final published index is also checked in the normal regression; repeated append after compaction preserves the same rows. The published path is omitted from the portable raw measurement receipt.

| Metric | Before compaction | After compaction |
|---|---:|---:|
| database_bytes | 16,961,536 | 3,289,088 |
| free_pages | 2,921 | 0 |
| free_bytes | 11,964,416 | 0 |
| page_count | 4,141 | 803 |

Elapsed: 48.021 ms (one observation, not a percentile). Fresh index bytes: 3,428,352. This does not measure transient disk or peak process memory. [Raw storage receipt](native-v0220-private-compaction.json).

## Reproduction

    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib projected_tests
    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib typed_retrieval_tests
    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib chunk_split_properties
    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --test prefix_index
    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --test prefix_index attachment_group_comparison -- --ignored --nocapture
    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --test prefix_index compaction_storage_comparison -- --ignored --nocapture
    cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example native_comparison -- --projection BASELINE_EVIDENCE CANDIDATE_EVIDENCE
    cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example native_comparison -- --rag-guards BASELINE_EVIDENCE CANDIDATE_EVIDENCE
    cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example allocation_probe -- dense 100000
    cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example allocation_probe -- rag-search 80 --fixture-dir=SHARED_TEST_DIRECTORY

For allocation comparison, use the identical allocation_probe source with the baseline, the same fixture file/path, and alternating fresh processes. General Journal object allocation reduction, controlled clean-build optimization and cumulative whole-native performance comparisons remain deferred. No new registry packages, production provider calls, Python changes or SQLite schema change.

## Final executable recheck

Repeat the complete projection CLI benchmark against the final candidate after the attachment-group changes. Fifteen alternating pairs; complete output equality. Shared-host timing variation is visible, but the SSE median improvement reproduces.

| Case | Before p50 ms | After p50 ms | Speedup |
|---|---:|---:|---:|
| markdown_1000 | 21.825 | 21.727 | 1.00x |
| sse_20000_sparse_false_ignored_false | 28.917 | 23.003 | 1.26x |
| sse_20000_sparse_false_ignored_true | 25.737 | 19.990 | 1.29x |
| sse_20000_sparse_true_ignored_false | 19.466 | 15.077 | 1.29x |
| sse_2000_sparse_false_ignored_false | 7.632 | 7.132 | 1.07x |

[Final executable recheck](native-v0220-fixed-projection-cli-final.json).

## Final release regression

Locked offline release, PROPTEST_CASES=1024. Ten changed Rust source/test/example files match between macOS and Windows after LF normalization. Seven runtime-source hashes match the Windows-staged Linux snapshot.

| Platform | Evidence | Transport | Ballistic | Process | Failed |
|---|---:|---:|---:|---:|---:|
| macOS ARM64, Rust 1.98.1 | 140 | 15 | 26 | 2 | 0 |
| Windows x64, Rust 1.94.1 (focused) | 22 | not rerun | not rerun | not rerun | 0 |
| Linux x64, Rust 1.100.0 (focused, isolated Docker) | 22 | not rerun | not rerun | not rerun | 0 |

Total 227 passed, zero failed. Manual diagnostics excluded from default suites and measured separately on macOS. Final Evidence CLI SHA-256: 50d4411ee6219d858661856d961fe8b7ac394cb327710d8b59f7891433e6dc79. Executable bytes 4,597,408 to 4,647,776 (+50,368). No build-time or binary-size improvement is claimed. The Journal full-object allocation count remains unchanged.
