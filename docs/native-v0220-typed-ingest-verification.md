# Typed RAG ingestion, reusable indexed capacity, and strict SSE projection

Baseline: `969828c86b7bb9ba55eb43439a680841bd541cce`.

## Runtime changes and boundaries

Markdown now produces private typed `ParsedDocument`, `Metadata`, `Chunk`, and `FacetMatch` values. The public parse/classify APIs still emit the existing JSON shape; owned chunk strings move into the public boundary value. Internal ingestion, guarded attachments and the process-local rebuild cache consume typed values directly. Cache entries remain bounded encoded payloads and are decoded only after revalidating the source. Persisted metadata and facet member names are serialized in the same lexical order as the previous sorted JSON maps; the existing v1/v2 SQLite schema, version, IDs, offsets, content hashes and integrity checks are unchanged.

The ingest transaction prepares five statements once (source, chunk, FTS/projection, facet, relation). The writer reuses these statements in existing insertion order and borrows heading-path slices for relation keys. It does not relax durability settings or skip existing source verification. v2 still uses bulk external-content rebuild and checks the actual FTS projection. The existing destination publication contract remains intact. The cache's retained payload representation is private, not a new persistence format or C ABI.

Ballistic uses a reusable compact lexical-index topology for ordinary and critical-tail order. The same topology yields parent arrays, duration arrays and integer-index lane finish state. Ready priorities, lexical ties, occupied lanes and checked duration arithmetic remain unchanged; materialization of selected lane names occurs at the output boundary. The existing candidate projection/serialization and exact-search contracts remain. Generated differential tests compare both orders, tail values and lane witnesses to the previous implementation, including unknown/held durations.

SSE summary consumption uses a strict top-level JSON projection retaining type, sequence_number, delta, response and code. Ordinary frame/event return APIs still return the complete original JSON. Unknown fields and subtrees are fully parsed/validated (duplicate decoded keys, syntax, integer limits, canonical finite numbers and nesting limits). Unescaped unused strings can be borrowed, and unused array/object values are not retained. Duplicate-key error precedence is preserved. The final completion response and failure privacy/ordering remain unchanged. Two new tests compare projection against full parse then field filtering and verify errors inside ignored fields. No new registry dependency, schema version, provider request, Python migration or C ABI export.

## File-backed v2 rebuild

Windows x64, Rust 1.94.1, locked release executables. Existing paired rebuild harness, actual temporary Markdown and reference files; full response receipts and ordered logical hashes (including v2 projection) match. One warmup, 7 alternating pairs for 160 sources and 3 for 1,000. Changed-source full rebuild: three pairs.

| Fixture | Chunks | Before p50 ms | After p50 ms | Before p95 ms | After p95 ms | Changed-source rebuild p50 before/after ms |
|---|---:|---:|---:|---:|---:|---:|
| 160 sources | 2100 | 735.08 | 663.37 | 823.45 | 869.66 | 548.04 / 519.73 |
| 1000 sources | 21125 | 8279.91 | 7360.06 | 8359.44 | 7747.25 | 6984.00 / 6228.52 |

The large v2 median improves 1.12x. Small-case p95 regresses. Shared host and unrelated compilation activity were present, so the timings are not a universal guarantee. The combined changes were measured together; neither the isolated statement preparation effect nor isolated typed-cache speedup is inferred. [Raw v2 rebuild](native-v0220-typed-ingest-rebuild.json).

## Full CLI follow-up

Existing seven-pair follow-up harness. Complete responses and logical table digest match. The previous Ballistic binary is from the baseline revision, and the Evidence binary is pinned below.

| Workload | Before p50 ms | After p50 ms | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|
| Ballistic 10000 tasks / 8000 workers | 299.33 | 230.61 | 350.94 | 300.39 |
| RAG v1 160 sources | 658.13 | 707.17 | 811.31 | 822.19 |

The full Ballistic schedule improves about 1.30x. The v1 rebuild shows an observed 7.5% median regression. Typed ingestion is retained as a shared contract simplification and measured v2/allocator improvement, not a universal rebuild speedup. No v1 schema or feature switch was introduced. [Raw follow-up](native-v0220-typed-ingest-followup.json).

## SSE projection CLI

Seven alternating pairs after one warmup per arm, full CLI request serialization, base64, strict SSE summary and output. Generated input and fixed clocks, including repeated sequences and completion. No live network calls. Every output byte matched.

| Input | Events | Before p50 ms | After p50 ms | Before p95 ms | After p95 ms | Peak WS median bytes before/after |
|---|---:|---:|---:|---:|---:|---:|
| Compact | 20000 | 112.45 | 111.87 | 121.12 | 120.62 | 14405632 / 16523264 |
| Ignored 2048-byte string | 2000 | 97.75 | 99.13 | 100.30 | 104.58 | 22503424 / 24563712 |
| Ignored nested object/arrays | 2000 | 139.96 | 109.75 | 141.20 | 117.34 | 23838720 / 25866240 |

The nested case improves about 1.28x; compact is essentially unchanged and the string case regresses slightly. Whole-process peak working set increases in these CLI samples. The projection is retained for the nested-payload improvement and nonretention of irrelevant event subtrees, not a general memory-saving claim. [Raw SSE samples](native-v0220-sse-projection-cli.json).

## Allocation requests and memory

Existing allocation_probe example, same fixture file and event counts, seven fresh-process alternating pairs. Output hashes match. Rust System allocator requests exclude SQLite C allocations and allocation overhead; additional peak live bytes exclude warmup and input construction. OS working set includes those costs.

| Workload | Rust allocation calls before/after | Additional requested-live peak bytes before/after | OS peak WS bytes before/after |
|---|---:|---:|---:|
| Markdown 1000 sections, public parse | 116048 / 71050 | 4712315 / 5002026 | 14131200 / 15089664 |
| SSE dense 100000 IDs | 700050 / 700050 | 102628 / 102628 | 15560704 / 15548416 |
| SSE sparse 100000 IDs | 700056 / 700056 | 6489322 / 6489322 | 20475904 / 20520960 |

Public Markdown allocation calls fall 38.8%, while requested-live peak grows 6.2%; the typed ingest path avoids the public JSON conversion, so these figures are not a direct ingest heap measurement. Dense/sparse events contain no ignored subtrees and show no Rust allocator gain from projection. No ranked per-callsite top-50 trace was collected. [Raw allocator samples](native-v0220-typed-ingest-allocation.json).

Evidence binary: 5,151,232 → 5,180,928 bytes; Ballistic binary: 1,086,464 → 1,088,512 bytes. Controlled clean-build timing was not measured; no release profile optimization is claimed.

Evidence baseline SHA-256: `153cdfb8149e3182606aa005059a7e73816695f70ac3d0ed47da7207f384c328`. Candidate: `5ed69fcc8a78fc15a88b3332e17a071abf59d3220628366a3cc717f9cae01f74`.

## SQL delta contract (not enabled)

The current v2 order is canonical source/chunk insertion order followed by explicit (BM25, rowid) selection. For an unchanged suffix source, its fresh-build row ID is 1 + the sum of prior source chunk counts + its local ordinal. If an earlier source changes its number of chunks, every later chunk rowid shifts; a naive in-place UPDATE preserving old IDs is therefore not equivalent to a fresh build. Source ID assignment and relation foreign keys also depend on the ordered manifest. Even the append-only case requires independent verification of the entire existing prefix, its owners, attachments and parser/schema version, not merely trusting metadata stored in the mutable DB.

A safe future implementation needs an independently trusted snapshot receipt, current guarded file reads, a precise manifest diff, preservation or explicit migration of the tie-order contract, delete/reinsert of all affected relations/facets/projection/FTS rows, rank=1 external-content integrity checks, and atomic publication of a separate candidate. The simplest compatible route is to restrict a first prototype to append-only unchanged prefixes and fall back to a full rebuild on all other changes. That proposal was not implemented or benchmarked in this revision. The existing bounded parse cache plus complete fresh SQL reconstruction remains the production path.

## Reproduction

```sh
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example rag_rebuild_compare -- OLD_EVIDENCE NEW_EVIDENCE v2
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example native_comparison -- --followup OLD_EVIDENCE NEW_EVIDENCE OLD_BALLISTIC NEW_BALLISTIC
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib sse::projected_tests
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example allocation_probe -- parse SAME_MARKDOWN_FILE
```

The Windows process-memory driver was executed locally, not published as a portable script. The CLI fixtures were generated in memory: compact events, events with a 2048-byte ignored string, and events with an ignored array of 16 objects, each containing a 96-character label, integer sequence and three string tags. All used fixed clocks and duplicate sequence numbers every seventeenth event. Process peaks were read using GetProcessMemoryInfo on a retained process handle after exit. Raw samples and binary pins are published.

## Release regression

Locked offline release with PROPTEST_CASES=1024. All eight changed Rust source files matched byte-for-byte by SHA-256 between Windows and Linux.

| Platform | Rust | Evidence | Transport | Ballistic | Process | Failed |
|---|---|---:|---:|---:|---:|---:|
| Windows x64 | 1.94.1 | 117 | 15 | 26 | not rerun | 0 |
| Linux x64 (network-isolated Docker) | 1.100.0 | 117 | 15 | 26 | 2 | 0 |

Total: 318 passed, zero failed. Manual diagnostics excluded by the default suites; paired CLI and allocation experiments executed separately on Windows. Linux's existing newer-compiler atomic fetch_update warning remains. macOS and Windows Process were not rerun. No live model/provider calls.
