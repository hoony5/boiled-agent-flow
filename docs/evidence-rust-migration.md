# Evidence Rust migration (v0.6.0)

## Implementation

The native executable and ABI implement Markdown parsing/facets, SQLite FTS5 index creation and search, ranked/diversified retrieval, source SHA and byte-span verification, pinned declarative QA, and existing JUnit/TRX report evaluation/counts. The v1 schema is unchanged. Python compatibility entry points remain; legacy host-specific SQL/callbacks and paired scorecard aggregation are not migrated.

## Verification and measurement

On Windows x64, Rust/Cargo 1.94.1, using the previous Python implementation at commit `71bdfaa` as a differential baseline:

| Check | Result |
|---|---|
| Markdown differential | 40/40 exact |
| SQLite content | 40 source, 140 chunk, 246 facet, 216 relation, 140 FTS and 5 metadata rows matched |
| Search differential | 81/81; all fields exact except BM25 float tolerance (relative 1e-7, absolute 1e-12) |
| QA differential | 13/13 |
| Standalone native CLI | RAG and QA passed |
| Native contract tests | 7/7 |

The search comparison includes cross-reading old/new index files. Both builds use identical schema bytes. Native tests also cover Unicode/CRLF byte spans, atomic index replacement, source drift, path/size guards, hardlink rejection, DTD rejection in UTF-16, skipped tests, and malformed XML.

Search benchmark: 40 documents, three warmups, five samples of ten searches per implementation, sequential local measurements including ABI/SQL/source I/O. Final median: Python 57.63386 ms; Rust 38.51803 ms; 1.4963x faster (33.17% lower latency). First native iteration was approximately 16% slower; canonicalizing roots once and reusing per-query verified source snapshots reduced redundant filesystem work while retaining SHA and bounds checks. This is a fixture result, not a system-wide speedup or cross-platform benchmark. The [raw measurement](evidence-rust-measurement.json) records the final samples.

Release binary sizes: standalone executable 4,132,352 bytes; ABI DLL 4,020,224 bytes. Binaries are local build artifacts, not part of the source release. Peak memory, energy, broader workloads, and non-Windows runtimes were not measured. No model or provider calls were made.
