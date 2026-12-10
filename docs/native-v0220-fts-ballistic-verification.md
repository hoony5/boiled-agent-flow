# Native FTS layout, scale, rebuild and indexed Ballistic search

Baseline: `890e5ac6239afb7ff9e9329d7030e70edeb00fc3`.

## Adopted runtime changes

RAG rebuild borrows heading strings from the parsed chunk, deserializes the heading path once for both FTS insertion and relations, and retains borrowed IDs for relations. ASCII character offsets are byte offsets; non-ASCII paths retain Unicode scalar counting. Frontmatter digests use the original contiguous bytes rather than a concatenated allocation. The new generated property compares facet text, positions, and ordering against the previous implementation (PROPTEST_CASES=1024). The earlier RegexSet experiment was slower and was rejected. The production FTS query, schema, source verification, atomic replacement and index versions are unchanged.

Ballistic bounded exact search accepts at most nine validated tasks. Map keys are assigned indices in the existing lexical order. A 16-bit placed mask tests dependency readiness; duration, dependency, finish, lane and length arrays replace per-node heap structures. Lane equivalence still uses the first lane with a particular available time. Branches restore lane availability and lengths; stale finish slots are never read without the parent's placed bit. The original checked arithmetic, pruning, traversal, budget/termination and lower-bound calculation remain intact. String lane witnesses are materialized only at improving leaves. No change to network, authorization, ABI, dependencies or Python.

## Ballistic exact-search benchmark

Windows x64, Rust 1.94.1, release, two warmups and 21 alternating pairs. Test-only previous string-keyed traversal serves as a differential oracle. Every search signature (lanes, bounds, proof flag, visited nodes, attempted flag and budget) matched. This measures the search function, not the CLI or real workers.

| Workload | Visited nodes | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|---:|
| Equal jobs, 4 lanes, bounded | 50,000 | 77.8254 | 2.5569 | 30.44x | 86.8944 | 2.6355 |
| Mixed jobs | 15 | 0.0132 | 0.0037 | 3.57x | 0.0137 | 0.0038 |
| Small budget | 15 | 0.0132 | 0.0036 | 3.67x | 0.0167 | 0.0039 |

The generated DAG regression varies labels, dependencies, zero/nonzero durations, workers and budget; the 50,000-node fixture additionally verifies exact exhaustion. The existing independent exhaustive scheduling property remains. No whole-process peak-memory or overall application speedup is claimed. [Raw Ballistic samples](native-v0220-ballistic-indexed-dfs.json).

## Real-file RAG rebuild comparison

Actual temporary Markdown sources and declared reference files; mixed Unicode, CRLF, headings and facets. Each full atomic rebuild is compared against the baseline on the same paths. All six logical tables have equal ordered row counts and typed, length-framed SHA-256 digests. Two fixtures: 160 sources with 12 sections (2,100 chunks including title/reference chunks), and 1,000 sources with 20 sections (21,125 chunks). Windows release CLI; one warmup and 7 or 3 alternating pairs, respectively. After modifying one source, a separate three-pair full rebuild comparison checks the changed logical index.

| Fixture | Original rebuild p50 ms | Final p50 ms | Original changed-source full rebuild p50 ms | Final p50 ms |
|---|---:|---:|---:|---:|
| 160 sources | 666.22 | 667.38 | 702.15 | 733.84 |
| 1,000 sources | 8,270.14 | 8,057.95 | 8,551.22 | 8,759.37 |

The retained changes remove allocations and duplicate decoding but do not establish a consistent rebuild speedup; the single-file-change full rebuild regresses in this shared-host sample. CLI size decreases from 5,136,896 to 5,133,312 bytes. The rejected RegexSet candidate (with other changes also present) measured 653.33→859.35 ms for 160 sources and 7,795.86→9,209.55 ms for 1,000 sources. It was reverted; these are separate runs, not a controlled single-variable attribution.

[Retained candidate and logical digests](native-v0220-rag-rebuild-borrowed.json), [rejected experiment](native-v0220-rag-rejected-regex-set.json).

## FTS query plan and physical layout experiments

These are isolated synthetic SQL rows with no real guarded source-file ingestion. On Windows, the probe measures exact candidate ID/order, binary64 score and content; all column references are exercised but this is not a full production search response comparison. The 2,000/100,000-chunk experiment uses 2 warmups and 7 alternating samples per arm. The legacy query plan scans FTS, joins canonical chunks/documents, optionally checks facets, and uses a temporary B-tree for ORDER BY. A materialized narrow winner subquery retained those joins and did not show a material gain. Using FTS5's hidden rank with the same BM25 weights removes the outer ORDER BY B-tree but performs its own rank sort.

| 100,000 chunks | Legacy p50 ms | Narrow CTE p50 ms | FTS rank p50 ms |
|---|---:|---:|---:|
| Broad | 637.41 | 649.65 | 415.01 |
| Owner filter | 465.42 | 465.54 | 476.07 |
| Dimension filter | 576.34 | 578.34 | 441.63 |
| Both filters | 434.72 | 434.62 | 644.88 |
| Tie, limit 1 | 432.49 | 443.29 | 222.22 |
| Rare/missing term | 190.61 | 201.20 | 34.60 |

All tested tuples matched; this does not prove general tie-order equivalence. Filter selectivity materially changes the trade-off. The rank and CTE rewrites are not enabled in production. FTS optimize reduced segments from 6 to 1; removing a redundant index and vacuuming the experimental database changed live bytes from 102,948,864 to 100,237,312 (-2.6%). The 100,000-chunk probe reports 41,906,176 bytes in source_chunks, 35,201,024 bytes in chunk_fts_content, and 8,101,888 bytes in chunk_fts_data. The schema remains unchanged. [Query plans, timings and dbstat](native-v0220-fts-layout-probe.json).

## Million-chunk scale

50,000 synthetic source records, 20 chunks each: 1,000,000 chunks, 32,298.83 ms SQL population, 1,031,241,728 live bytes (about 983.5 MiB), nine FTS segments. Three paired measurements per case; each compared candidate tuple list matched.

| Query | Legacy p50 ms | Rank p50 ms |
|---|---:|---:|
| Broad | 6,173.72 | 4,092.21 |
| Both filters | 3,940.64 | 4,458.79 |
| Rare/missing | 1,690.44 | 312.84 |

These synthetic results are not proof of million-file production ingestion, secure source verification, end-to-end RAG latency or peak memory. Other host builds were active. [Raw million-chunk probe](native-v0220-fts-million.json).

## External content and incremental lower bound

An isolated 10,000-chunk external-content FTS prototype uses an auxiliary projection table plus view over canonical chunk/document rows. The two-way logical FTS projection difference is zero; six tested candidate tuple lists matched. Original live bytes 10,313,728; prototype compact file 7,344,128 (about 28.8% smaller, with VACUUM included). The external FTS rebuild measured 72.71 ms. Five alternating measured pairs after two warmups: broad query 55.51→58.66 ms, owner filter 50.99→55.75 ms, dimension filter 54.03→57.61 ms, combined filter 41.93→45.11 ms, tied limit-one 42.51→45.61 ms, rare/missing 15.93→14.01 ms. Production migration would need stable rowid mapping, old-format compatibility, complete logical/schema checks and representative real-corpus tests. Not adopted. [External-content prototype](native-v0220-fts-external-content.json).

A separate 100,000-chunk SQL-only experiment compares fresh population plus a 20-row source rewrite with copying the old synthetic database plus the same rewrite, including quick/foreign-key checks. Three alternating pairs: 4,330.16→1,256.11 ms. All tested queries and both-direction logical differences across six synthetic tables matched. This is a lower-bound experiment, not a production incremental API; it excludes guarded source reads/parsing and real relation/attachment rebuilding. A prior index is not a trusted source of derived evidence. No source verification was removed. [Incremental lower-bound experiment](native-v0220-fts-incremental-floor.json).

## Reproduction

```sh
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example fts_layout_probe -- 2000 100000
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example fts_layout_probe -- --million
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example fts_layout_probe -- --external
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example fts_layout_probe -- --incremental
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example rag_rebuild_compare -- BASELINE_EVIDENCE CANDIDATE_EVIDENCE
cargo test --release --locked --offline --manifest-path native/ballistic/Cargo.toml --lib indexed_dfs_comparison -- --ignored --nocapture
```

No live model/provider calls. Transport was inspected; no production transport optimization is claimed.

## Release regression

All seven changed Rust source, test and example files were byte-identical by SHA-256 on Windows and macOS. Locked offline release tests with PROPTEST_CASES=1024:

| Platform | Rust | Evidence | Transport | Ballistic | Failed |
|---|---|---:|---:|---:|---:|
| Windows x64 | 1.94.1 | 103 | 13 | 22 | 0 |
| macOS ARM64 | 1.98.1 | 103 | 13 | 22 | 0 |

Total: 276 passed, zero failed. Seven manual Evidence diagnostics and one manual Ballistic diagnostic per platform were excluded by the default suites. The new indexed DFS diagnostic and FTS/rebuild experiments ran separately on Windows. Linux and unchanged Process were not rerun for this revision. No live model/provider calls.
