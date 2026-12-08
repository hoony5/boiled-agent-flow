# Native scheduling and retrieval follow-up

Baseline: `0aadaa82d4d3762396a9d39249545804ea840161` (v0.22.0 plus native QA and artifact CLI commands).

## Design

- For 64 or more effective worker lanes, minimum-tree selection and updates replace the linear scan while retaining the exact earliest-start/lowest-index tie-break. Small lane counts retain the scan. Candidate selection moves the winning object rather than cloning it; empirical calibration uses a lower-median selection instead of a full sort.
- RAG ingestion reuses authorized root checks, pinned digests and prepared SQL statements. Diversified ranking retains the legacy first-seen owner and score ordering without repeatedly scanning exhausted groups. Selected records move rather than clone.
- Native JSON validation and canonical file export share the strict parser and owned-file creation path. Search aliases, ignored terms and explicit Rust references no longer require an interpreter adapter. Tokenless searches still validate budgets and filters.
- No new runtime dependencies or ABI versions.

## Local Windows measurement

Rust 1.94.1, native release binaries. Two warmups and seven alternating samples per arm; process launch, JSON encoding and result transfer are included. The host was shared with other builds, so these are local workload observations rather than general performance guarantees.

| Scenario | Before p50 (ms) | After p50 (ms) | Speedup |
|---|---:|---:|---:|
| 10,000 independent tasks, 8,000 workers | 647.18 | 407.46 | 1.59x |
| RAG build, 160 documents with 12 procedure sections each | 819.73 | 670.49 | 1.22x |

Both operations returned equal JSON on every measured execution. The RAG comparison also matched the sorted logical contents of the six application tables: source documents, chunks, facets, relations, FTS and metadata. The raw database files themselves were not compared. No live model calls were made; peak memory was not measured.

The Ballistic CLI decreased by 9,728 bytes (1,094,656 to 1,084,928). The Evidence CLI increased by 18,944 bytes (5,065,216 to 5,084,160). The RAG p95 did not improve in this small sample; the retained claim is limited to the measured median.

Raw samples and result digests: [measurement](native-v0220-followup-measurement.json).

Reproduce with release builds of both revisions and the native comparison example:

```sh
cargo run --release --locked --manifest-path native/evidence/Cargo.toml --example native_comparison -- --followup BEFORE_EVIDENCE AFTER_EVIDENCE BEFORE_BALLISTIC AFTER_BALLISTIC
```

The public checkout remains Rust-only. The private host, live provider integration and general platform process support are outside this change.

## Windows verification

All four locked release builds succeeded. With `PROPTEST_CASES=1024`, Ballistic passed 19 tests, Evidence 80, Process 11 and Transport 13 (123 total, zero failures). The comparison example also ran successfully against both revisions.
