# Explicit native RAG store v2: compatibility, integrity and scale

Baseline: `b1560c6c0d922fb67af875531ac9b23838ca1af7`.

## Adopted implementation

The original v1 builder and v1 query remain the default. The new `rag_build_v2` JSON operation and `rag build-v2` named CLI action explicitly choose the v2 format. Both formats support the existing search, info and source-verification operations. No implicit migration occurs. An existing index can be rebuilt only by the same-format builder; an unrelated file or a mismatched index version is rejected. To migrate, build a separate v2 file from the original manifest, guarded files and pins, verify it and change the caller's configured path only after comparing its receipts. Do not convert a mutable prior index into trusted source evidence.

```sh
boiled-evidence rag build-v2 --db index-v2.sqlite3 --root skills --source skills/example/SKILL.md
boiled-evidence rag info --db index-v2.sqlite3
boiled-evidence rag verify --db index-v2.sqlite3 --root skills
boiled-evidence rag search --db index-v2.sqlite3 --root skills --query "verify transaction recovery"
```

The v2 schema stores `source_chunks.chunk_row INTEGER PRIMARY KEY` as the canonical rowid, preserves unique string chunk IDs and their relation/foreign-key contracts, and stores one small heading/facet text projection keyed to each canonical row. The external-content FTS view derives owner, description and content from canonical rows; the FTS rowid is explicitly set to the canonical chunk rowid during insertion. It is not a text-ID lookup. The new candidate query joins directly by this rowid and retains the previous BM25 weights, owner and facet filters. Its explicit total order is (BM25 score, rowid). A full fresh rebuild assigns rowids in source/chunk insertion order. v1's implicit equal-score ordering is not a universal contract; do not assume equivalence for arbitrarily reordered or independently modified indexes.

## Validation and trust boundary

The v2 reader requires its exact store version, chunk and facet versions, a portable LF-normalized schema SHA-256, and a matching SQLite schema shape (the reference shape is created from the pinned bundled schema). A missing projection, an altered schema or a v2-to-v1 version relabel is rejected by the new reader. This schema pin is a format check, not authentication of all mutable database contents. The original guarded source/identity/byte-span/SHA-256 checks remain in force for returned evidence. Explicit verify rechecks all indexed source files.

The builder parses guarded source files and attachments using the original path and pin contracts, constructs a separate temporary database, runs SQLite quick and foreign-key checks, checks that every canonical chunk has its projection, and runs the external-content FTS integrity-check with rank=1 (including indexed-content consistency). It then uses the existing publication path. No new concurrent-publication guarantee beyond the original builder is asserted. v2 reader validation also occurs in the search snapshot; raw unversioned host-owned v1 candidate fixtures remain supported. The v2 schema is deliberately strict: arbitrary schema changes and unsupported maintenance that changes the schema shape are not transparent upgrades. VACUUM was included in the regression.

A pre-existing named CLI defect was exposed by guard-rich fixtures: a same-source guard has no lexical matched_terms, and the brief projection previously rejected the entire response. The brief projection now explicitly reports a guard with an empty matched_terms list and selection_reason, while ordinary hits still require the field. Full-content and JSON-search responses remain unchanged.

## Deferred cache adoption and persistence contract

The previously measured process-local parsed-value prototype is not a production incremental API. It now explicitly exercises the v1 insertion format. A one-shot CLI cannot amortize a process-local cache across invocations; the previous 1.19x gain in an in-process experiment excluded cache construction and did not measure heap usage. Do not persist untrusted derived values as evidence merely because a hash stored beside them matches.

For a future long-lived Rust host, use a bounded cache with explicit entry and owned-payload-byte budgets and an independently measured peak-memory ceiling. Account for key storage, indexes, allocator overhead and the single decoded/parsed working entry separately; serialized bytes alone are not a heap bound. A cache hit must revalidate the current allowed roots, canonical/lexical path, current source bytes and caller pin. Identity includes parser/facet versions and all inputs affecting derived values. Rebuild canonical SQL rows, relations, attachments and FTS in deterministic order, or prove a versioned delta contract with stable rowids. Persisted derived content requires a trusted producer and independently authenticated receipt/pin; a mutable prior database cannot authorize new evidence. Preserve fresh guarded reads and atomic publication. No persistent cache or production delta-update API is enabled in this revision.

## Reproduction

```sh
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --test rag_v2
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example rag_v2_scale -- OLD_EVIDENCE NEW_EVIDENCE 100
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example rag_v2_scale -- OLD_EVIDENCE NEW_EVIDENCE 1000
```

The scale harness creates actual temporary Markdown files, supplies independent SHA-256 pins, compares fresh v1/v2 construction receipts and length-framed typed logical row hashes (canonical rows, relation rows, FTS projection/rowids and shared metadata), verifies each source using the real verifier, and checks that the previous executable rejects v2. Build observations are single runs, not p50 estimates; paired search measurements use the real CLI and guarded evidence retrieval. No live provider or model calls.

## Actual 100,000-chunk file-backed scale test

Windows x64, Rust 1.94.1, locked release binaries, generated temporary Markdown files with 100 sources and 1,000 sections per source (5,367,500 original bytes). Both fresh indexes were built from the same files and independently supplied SHA-256 pins. All six typed logical row digests, including explicit rowid mapping and FTS content, matched. The old executable rejected the v2 format. Full source verification passed for both. The fixture is synthetic text in actual files, not a production corpus.

| Metric | v1 | v2 |
|---|---:|---:|
| Chunks | 100,000 | 100,000 |
| Index bytes | 179,896,320 | 164,356,096 |
| One observed build ms | 32,902.48 | 34,131.79 |
| One full-source verify ms | 128.03 | 132.07 |

The index decreased by 8.64% (about 14.82 MiB). The v2 single build observation was about 3.7% slower. The larger saving seen in the earlier SQL-only projection prototype does not transfer directly to this corpus, which includes actual facets and relations.

Real CLI search, one warmup and seven alternating pairs per query, 16,000-byte context budget. All four complete responses matched on this fixture. Candidate and selected counts are included so an empty-result query is not confused with nonempty retrieval.

| Query | Candidates / selected | v1 p50 ms | v2 p50 ms | v1 p95 ms | v2 p95 ms |
|---|---:|---:|---:|---:|---:|
| Broad | 256 / 52 | 1497.89 | 368.56 | 1568.85 | 420.20 |
| Owner filtered | 256 / 52 | 1268.49 | 180.67 | 1355.51 | 208.68 |
| Owner and procedure facet | 0 / 0 | 1237.64 | 165.43 | 1286.92 | 186.86 |
| Rare terms | 256 / 51 | 119.72 | 89.37 | 131.14 | 98.66 |

The largest measured median gain for a nonempty result is 7.02x; the broad query improves 4.06x. The combined filter returns no candidates in this scale fixture, and its improvement is not a nonempty search speedup. Separate small-corpus contract tests cover filtered candidate and search equivalence. These are CLI and file-backed search timings, not just SQLite kernel timings, and were obtained on a shared host.

[Raw 100,000-chunk samples and logical digests](native-v0220-rag-v2-scale-100k.json).

## Actual 1,000,000-chunk file-backed scale test

Windows x64, Rust 1.94.1, locked release executables, 1,000 generated Markdown source files and 1,000 sections per source (53,675,000 original bytes). Both fresh v1/v2 indexes contain exactly one million chunks. All six typed logical row digests, including rowid and FTS projection, matched; complete guarded source verification passed and the previous executable rejected v2. This is real file ingestion with generated text, not a customer corpus.

| Metric | v1 | v2 |
|---|---:|---:|
| Chunks | 1,000,000 | 1,000,000 |
| Index bytes | 1,804,906,496 | 1,649,586,176 |
| One observed build ms | 455,222.43 | 433,681.66 |
| One full-source verify ms | 614.46 | 616.46 |

Storage decreased by 8.61% (155,320,320 bytes). The one v2 build observation was about 4.7% shorter, but single observations on a shared host do not establish a reliable build speedup.

One warmup and three alternating measured search pairs per query, 16,000-byte context budget. All complete query responses matched.

| Query | Candidates / selected | v1 p50 ms | v2 p50 ms | v1 p95 ms | v2 p95 ms |
|---|---:|---:|---:|---:|---:|
| Broad | 256 / 52 | 20286.33 | 2517.43 | 21006.82 | 2683.46 |
| Owner filtered | 256 / 52 | 17949.53 | 958.19 | 18220.27 | 1187.85 |
| Owner and procedure facet | 0 / 0 | 18307.39 | 1235.42 | 18607.62 | 1297.88 |
| Rare terms | 256 / 51 | 369.24 | 192.93 | 450.01 | 210.16 |

Broad median improvement 8.06x, owner-filtered 18.73x, rare terms 1.91x. The combined filter is an empty result, not a nonempty retrieval improvement. With three samples p95 is the maximum observed sample. The absolute timings and ratios are workload- and host-dependent; the real production corpus and allocator peak memory were not measured. No model/provider calls.

[Raw million-chunk file-backed measurements](native-v0220-rag-v2-scale-million.json).

## Release regression

Locked offline release suites, PROPTEST_CASES=1024. Eight changed SQL/Rust files matched across Windows, macOS and Linux by SHA-256.

| Platform | Rust | Evidence | Transport | Ballistic | Process | Failed |
|---|---|---:|---:|---:|---:|---:|
| Windows x64 | 1.94.1 | 110 | 15 | not rerun | not rerun | 0 |
| macOS ARM64 | 1.98.1 | 110 | 15 | 25 | 2 | 0 |
| Linux x64, network-isolated Docker | 1.100.0 | 3 (v2 targeted) | not rerun | not rerun | not rerun | 0 |

Total 280 passed, zero failed in the final runs. The first Windows CLI fixture exposed the existing brief-guard defect and a query-score threshold test error; the initial macOS fixture also depended on path-derived ordering to select a guard. The final deterministic fixture verifies guard insertion without lexical matches under both formats. Prior failures were corrected and the final suites passed. Linux's existing newer-compiler atomic fetch_update warning remains; unchanged Linux full suites were not rerun. No new dependencies or C ABI exports.
