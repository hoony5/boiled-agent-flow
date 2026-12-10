# Indexed Ballistic order, JSON integer fast path, borrowed SSE and RAG experiments

Baseline: `7abe6bab052819c81b8152562c6b52a44920a2d1`.

## Adopted runtime changes

* Ballistic assigns integer IDs in the existing BTreeMap lexical order, constructs a compact CSR follower array, and uses a binary heap keyed by tail priority and reverse lexical index. The old order is the test-only differential oracle; cycle rejection, ready order and returned names remain unchanged.
* The shared JSON parser's optional `arbitrary_precision_fast_path` feature accepts only syntactically exact ordinary integers representable by i64 or u64. Negative zero, malformed tokens, overflowing integers, exponent and fractional syntax go through the original Number parser. Evidence opts in explicitly; Ballistic and Process retain the old default path. No new package or numeric contract. Differential properties and serialized representations were tested under both consuming feature sets, including error order and byte limits.
* SSE sequence identities for ordinary integers avoid transient string ownership and preserve signed/unsigned identity; wide integers retain their exact text. Nonintegral sequence values still do not deduplicate. Existing event-type counters update borrowed keys before allocating a new key. Failure handling and privacy remain unchanged.
* Transport borrows a complete line from BufReader until the next read, then consumes the pending bytes. Spanning lines are copied into the same bounded reusable buffer; the first buffer is not scanned twice. `memchr` 2.8.4 is an already pinned transitive package, now a direct dependency in Transport only. No new registry package version. EOF, Interrupted, timeout, oversized line, lazy DONE, authentication, TLS and no-retry contracts are retained.
* The FTS and verified parsed-cache changes are examples/test-only prototypes; the production v1 schema and rebuild API remain unchanged.

## Ballistic topological order

Windows x64, Rust 1.94.1, release, two warmups and eleven alternating pairs. The same dependency map and optional priorities are supplied to the legacy and new functions. Every returned order matches. Kernel/function timing excludes CLI and full schedule projection.

| Shape | Tasks | Tail priority | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---|---:|---:|---:|---:|---:|
| Chain | 10000 | No | 14.6050 | 6.2477 | 2.34x | 15.6341 | 7.9476 |
| Chain | 10000 | Yes | 16.3644 | 8.2551 | 1.98x | 18.2670 | 9.3983 |
| Wide | 10000 | No | 16.6749 | 7.0849 | 2.35x | 17.7750 | 8.6783 |
| Wide | 10000 | Yes | 18.1152 | 8.8873 | 2.04x | 19.4798 | 11.1754 |
| Joined | 50000 | No | 175.1353 | 111.4380 | 1.57x | 205.6644 | 118.4131 |
| Joined | 50000 | Yes | 184.5432 | 114.9827 | 1.60x | 206.0072 | 122.8462 |

[Raw order measurements](native-v0220-indexed-order.json).

## JSON integer parsing

Same-process parser comparison, 11 alternating pairs after two warmups; equal complete Value and serialization for fixture inputs. The Evidence arbitrary-precision mode improved; the experimental ungated default-feature mixed path regressed, so default-feature optimization was rejected. These timings were captured before introducing the feature gate; the enabled Evidence implementation is unchanged and the disabled default path is the old parser.

| Fixture | Mode | Before p50 ms | After p50 ms | Speedup |
|---|---|---:|---:|---:|
| 100000 integers | preserving | 23.9991 | 15.4347 | 1.55x |
| 100000 integers | canonical | 24.9058 | 14.3564 | 1.73x |
| 20000 objects | preserving | 26.7033 | 23.5124 | 1.14x |
| 20000 objects | canonical | 25.5282 | 20.9004 | 1.22x |
| 30000 mixed rows | preserving | 28.4865 | 25.8935 | 1.10x |
| 30000 mixed rows | canonical | 30.0597 | 25.6967 | 1.17x |

The rejected default-feature mixed case was 15.5851→17.1197 ms preserving and 13.0659→14.8807 ms canonical. No claim of faster default-mode JSON after feature gating. [Enabled-mode samples](native-v0220-json-integer-evidence.json), [rejected ungated default-mode samples](native-v0220-json-integer-default-rejected.json).

## SSE line borrowing

Fixed in-memory input (no HTTP/network timing), 11 alternating pairs after two warmups, same current SSE parser/summary on both arms. The initial scalar newline search was slower; using the already locked memchr and reusing the first spanning buffer corrected it. Results and error/line boundary tests compare against the previous copying reader.

| Events / delta bytes | Line before p50 ms | After ms | Full consume before p50 ms | After ms | Full p95 before ms | After ms |
|---|---:|---:|---:|---:|---:|---:|
| 50000 / 32 | 3.9706 | 2.4749 | 79.7602 | 76.5466 | 88.1505 | 91.2869 |
| 10000 / 2048 | 4.0780 | 2.6979 | 40.7937 | 39.0676 | 50.7464 | 51.7396 |
| 1000 / 16384 | 2.4123 | 2.8742 | 38.9889 | 31.0463 | 42.9437 | 44.2771 |

The long-line microbenchmark and all full-consume p95 samples regress; the observed median full-consume gains are modest and subject to shared-host variance. No universal throughput or memory reduction claim. [Final samples](native-v0220-transport-borrowed-lines.json), [rejected scalar scan](native-v0220-transport-scalar-rejected.json).

## Verified parsed-cache rebuild prototype

A trusted process-local cache contains only values derived by the current parser and keyed by exact lexical path. Every potential hit re-reads the current source under current allowed roots and caller pin, checks canonical path and SHA-256, then borrows the prior parsed value only when those inputs match. Misses use the existing guarded parser (and may read a changed source twice). Attachments are re-read and parsed by the existing path. SQL rows are always rebuilt in a fresh database using the original insertion helpers and integrity checks. No persistent/untrusted prior index is treated as a source of evidence.

The normal test changed one of eight real temporary source files and compared all six ordered logical table hashes and receipts; incorrect caller pin and disallowed roots were rejected. The 500-source experiment changed five sources, reused 495 parsed values, and compared all logical table hashes on every run. Three alternating pairs after one warmup: 2753.70→2320.55 ms p50 (1.19x), 3074.74→2971.21 ms p95. Initial cache creation 733.98 ms; cached serialized JSON size 7,349,500 bytes (not heap measurement). These timings include all guarded reads, full SQL ingest and quick/foreign-key checks but exclude publication and initial cache construction. No production incremental API was introduced.

[Verified parsed-cache experiment](native-v0220-verified-parse-cache.json).

Production design constraints for later adoption: keep parser/facet/schema version and exact lexical-path inputs in the cache identity, enforce a measured byte/entry cap, never expose a writable derived cache as trusted evidence, revalidate each current root and source pin, reconstruct all relation/attachment/FTS rows in canonical input order, and preserve atomic publication. A persisted cache would require an independently trusted producer receipt and pin; a hash read from the same untrusted cache is insufficient. A delta-update v2 design must also preserve stable row IDs and ranking tie behavior across added/deleted/reordered sources; this prototype intentionally retains fresh SQL ingest.

## V2 external-content rowid and stable top-K prototype

The 100,000-chunk synthetic prototype projects heading and facet text into a rowid-keyed auxiliary table and derives the remaining FTS content from canonical chunks/documents. Canonical chunk rowid equals FTS rowid. The v2 query joins directly on rowid instead of looking up text chunk IDs. The prototype explicitly defines a total order (BM25 score, rowid); the old implicit v1 order is observed to match in this fixture, not assumed as a general legacy tie contract. It checks both-direction FTS projection equality, rowid equality and FTS external-content integrity-check (rank=1). The SQLite schema is changed only in this temporary example database.

The alternative rank cursor consumes the entire cutoff-score tie group, uses a max heap bounded by K rank/rowid keys, and retrieves the selected payloads after sorting the winners. This proves the explicit v2 ordering for the scanned finite scores, without relying on arbitrary tie order from the FTS rank cursor. The underlying SQLite rank sorter itself may materialize the entire match set; K is not a process-memory bound.

Windows release, two warmups and seven alternating pairs; every direct and streaming candidate tuple (ID, binary64 score, content) matched explicit v1 stable ordering. This is SQL-only, not full guarded search or a production migration.

| Query | Stable v1 p50 ms | Direct v2 p50 ms | Rank stream v2 p50 ms | Stream rows visited |
|---|---:|---:|---:|---:|
| Broad | 595.74 | 331.06 | 576.53 | 14287 |
| Owner filter | 435.18 | 202.76 | 517.57 | 1787 |
| Facet filter | 417.91 | 240.38 | 415.86 | 4763 |
| Both filters | 282.54 | 138.33 | 465.83 | 603 |
| Tie limit 1 | 292.70 | 149.86 | 220.55 | 14287 |
| Rare/missing | 123.51 | 75.90 | 122.32 | 14286 |

Live bytes before: 102,948,864; compact v2 file after dropping old FTS and vacuum: 69,156,864 (-32.8%). Building the projection, external FTS and integrity check took 1,209.13 ms in this synthetic index. Projection differences and rowid mapping differences were both zero. The direct v2 path is the stronger candidate; the rank-stream variant did not outperform it here.

[Raw V2 query plans, measurements and layout](native-v0220-fts-rowid-v2.json).

### Production compatibility specification (not enabled)

Maintain v1 reads unchanged. A v2 store must have an explicit new version and schema pin; do not silently reinterpret old indexes. On new construction, assign the canonical chunk rowid once, insert exactly the corresponding FTS rowid, and retain one projection per canonical row. The validated invariants are a bijection between canonical chunks and FTS rowids, matching content projection, intact owner/facet filtering, and finite weighted BM25 score. A version-aware reader uses the v2 direct join only after a verified v2 construction and schema check. Legacy readers must fail closed rather than opening an incompatible format.

The v2 ordering contract is (score, rowid) with an explicit deterministic rowid assignment by canonical source/chunk insertion order. Rebuild/migration must reverify the original files, preserve all source and relation data, run quick_check, foreign_key_check, FTS integrity-check and logical equivalence checks, then publish atomically. Legacy implicit ties cannot be promised identical for arbitrary indexes; document the explicit v2 tie contract and test old-reader rejection and v1/v2 compatibility on real corpora before any opt-in migration. Incremental replacement must preserve or explicitly redefine stable rowid ordering, rebuild all affected relations and references, and cannot trust a mutable prior DB as evidence. No version, schema, or public API is changed in this batch.

## Reproduction

```sh
cargo test --release --locked --offline --manifest-path native/ballistic/Cargo.toml --lib indexed_order_comparison -- --ignored --nocapture
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --test json_integer_compat -- --ignored --nocapture
cargo test --release --locked --offline --manifest-path native/transport/Cargo.toml --lib borrowed_line_comparison -- --ignored --nocapture
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib rag_verified_parse_cache_comparison -- --ignored --nocapture
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example fts_layout_probe -- --rowid-v2
```

## Cumulative and full CLI comparison

Windows release executables. The cumulative Evidence comparison uses the previously pinned `73cd1c9` executable (SHA-256 `bbf06f5e0b3508dcd0c9a4c158984ae0b5910a5264f6804d0050d55aa3e8d483`) and the current candidate (`143fbd168812cf36f39e21dcdb3dedb509e98b6192bb0af4202d7a8d71ec361c`). Two warmups and 31 alternating pairs per workload using the existing native_comparison --hotpaths harness. All complete responses matched. Timings include CLI startup, JSON and I/O; shared host, including unrelated and validation work.

| Workload | Baseline p50 ms | Candidate p50 ms | Baseline p95 ms | Candidate p95 ms |
|---|---:|---:|---:|---:|
| Chain 12000 | 87.20 | 84.27 | 101.71 | 90.96 |
| Connected diamonds 18001 | 133.78 | 117.91 | 149.81 | 126.08 |
| Dense diamonds 3000 | 56.42 | 56.15 | 61.44 | 65.21 |
| Disconnected diamonds 18000 | 114.89 | 106.65 | 126.43 | 115.43 |
| Repeated diamonds 18000 | 111.53 | 104.80 | 123.59 | 113.94 |
| Skill rank 512 | 70.37 | 66.59 | 82.63 | 76.83 |
| RAG 80 sources / 640 sections | 154.39 | 82.74 | 173.20 | 91.44 |

The cumulative RAG p50 improves 1.87x in this fixture, not the entire agent runtime. [Raw cumulative comparison](native-v0220-cumulative-hotpaths.json).

The current-batch full CLI comparison uses the previous `7abe6ba` Evidence binary and a freshly built `7abe6ba` Ballistic binary. The existing --followup harness uses seven alternating pairs. Ballistic 10000 tasks / 8000 workers: 371.64→356.98 ms p50 (1.04x); p95 378.13→380.76 ms. RAG rebuild 160 sources: 713.00→717.16 ms p50, p95 744.99→786.92 ms. All full responses and the logical rebuild table digest matched; graph-order kernel improvement must not be confused with total schedule speedup. Ballistic baseline SHA-256 `a9efd5cd6056fb111381b9f001787984ce0f8f6a2284ea858f219c3fb6b62cb0`, candidate `15e955853a4ed027e609a25c6ef6eedd474b7476d6d8f7b7b3a8b39b5536eb03`. [Full CLI batch comparison](native-v0220-native-batch-followup.json).

A separate CLI SSE replay includes base64/JSON input and fixed zero elapsed times, with every seventeenth event repeating the preceding sequence. Eleven alternating pairs after two warmups. 2000 events: 78.61→77.03 ms p50 (117 duplicates); 20000 events: 133.93→126.04 ms p50 (1176 duplicates). All stdout bytes matched. Both p95 values increased slightly. No live provider/network calls or whole-process peak-memory comparisons. [Raw SSE CLI comparison](native-v0220-sse-cli-comparison.json).

## Release regression

Locked offline release, PROPTEST_CASES=1024. Ten production, manifest and prototype source hashes matched the Linux source snapshot byte-for-byte.

| Platform | Rust | Evidence | Transport | Ballistic | Process | Failed |
|---|---|---:|---:|---:|---:|---:|
| Windows x64 | 1.94.1 | 107 | 15 | 25 | 12 | 0 |
| Linux x64 (network-isolated Docker) | 1.100.0 | 107 | 15 | 25 | 2 | 0 |

Total: 308 passed, zero failed; manual diagnostic tests excluded by default, new measured diagnostics executed separately on Windows. The initial Windows shared Cargo target Transport build failed with E0308 involving two compiled serde_json Value identities. Cargo tree listed only serde_json 1.0.154. A fresh Transport-specific target passed all 15 tests without source changes; the exact underlying stale-artifact mechanism was not independently proven. Linux was already verified from a fresh target. Existing newer-compiler atomic fetch_update deprecation warnings remain. macOS was not rerun in this batch. No live model/provider calls.
