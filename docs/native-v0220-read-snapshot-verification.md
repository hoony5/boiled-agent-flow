# RAG context assembly and read-snapshot verification

Baseline: `5b3e2c8f0698b07c746af0e6422a88609ffa843f`.

## Bottleneck diagnosis

Windows x64, Rust 1.94.1, release, locked offline dependencies. The manual Rust diagnostic reconstructs context assembly with the production helpers and checks the entire result against normal assembly. Two warmups and 21 alternating measured calls per case; 80 synthetic sources, eight procedure sections per source, with an additional precondition section in the guard-rich case. Each search produces 256 ranked candidates.

| Fixture / byte budget | Guard SQL calls / found | Guard SQL p50 ms | First source verification p50 ms | Cached chunk verification p50 ms | Normal assembly p50 ms |
|---|---:|---:|---:|---:|---:|
| Original / 512 | 256 / 0 | 66.83 | 0.72 | 0.00 | 70.68 |
| Original / 16000 | 256 / 0 | 52.23 | 17.43 | 0.09 | 75.75 |
| Original / 36000 | 256 / 0 | 62.03 | 20.10 | 0.60 | 84.74 |
| Guard-rich / 512 | 176 / 176 | 46.33 | 0.62 | 0.00 | 47.27 |
| Guard-rich / 16000 | 176 / 176 | 42.35 | 27.42 | 0.00 | 75.46 |
| Guard-rich / 36000 | 176 / 176 | 37.74 | 44.73 | 0.17 | 84.89 |

These stage medians are not additive and first-source verification includes path, file identity, reading, SHA-256 and chunk checks. This experiment does not isolate SHA-256 cost. Repeated guard queries are the largest measured stage on the original fixture and remain substantial with actual guards.

## Change

The internal `search` function owns a read-only SQLite connection. It now performs candidate selection, ranking and guard-assisted context assembly in one explicitly deferred transaction. Candidate and guard rows share the same SQLite read snapshot, rather than acquiring a new read transaction for each guard query. The store-version check still happens when opening the connection. The caller-owned `candidates`, `nearest_guard` and `assemble` functions retain their existing contracts.

No guard lookup, source verification, allowed-root validation, byte-span check, digest check, result ordering, dependency, schema or ABI was removed or changed. Errors still abort the search; the transaction is released by commit on success or RAII on failure. No persistent query cache is introduced. The read transaction can hold a shared lock longer in rollback-journal mode or retain a WAL snapshot longer; concurrent writer latency was not measured. Source files are not covered by the SQLite snapshot and remain subject to the existing guarded verification.

## Paired release comparison

The Rust diagnostic reconstructs the previous autocommit path and alternates it with production `search` in the same process. Two warmups and 31 measured pairs per case. The complete returned JSON value is compared with the original response after every timed call. Timings include opening the read-only index, candidate selection, lexical ranking, guard selection, file verification and response construction, not process launch or fixture creation. Shared-host measurements, not a universal performance guarantee.

| Fixture / byte budget | p50 before ms | p50 after ms | Speedup | p95 before ms | p95 after ms |
|---|---:|---:|---:|---:|---:|
| Original / 512 | 73.95 | 32.29 | 2.29x | 93.28 | 48.94 |
| Original / 16000 | 96.66 | 63.26 | 1.53x | 120.63 | 77.86 |
| Original / 36000 | 107.65 | 63.08 | 1.71x | 123.79 | 84.39 |
| Guard-rich / 512 | 59.95 | 34.45 | 1.74x | 70.28 | 42.92 |
| Guard-rich / 16000 | 91.77 | 70.20 | 1.31x | 111.11 | 78.52 |
| Guard-rich / 36000 | 116.10 | 92.65 | 1.25x | 137.47 | 109.49 |

All six cases improved at both p50 and p95. No whole-process memory, binary size, external CLI latency, concurrent writer latency or live model/provider calls were measured.

Raw samples and counters: [assembly substages](native-v0220-context-substages.json), [snapshot comparison](native-v0220-read-snapshot-comparison.json).

```sh
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib rag_context_substages -- --ignored --nocapture
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib rag_search_snapshot_comparison -- --ignored --nocapture
```

The normal regression compares old and new search results for guard-free and guard-rich fixtures, four budgets, and post-index file modification. All passed on Windows.

## Release regression

Windows x64, Rust 1.94.1, locked offline release: Evidence 96 passed, 0 failed, 3 manual diagnostics ignored by the default suite; Transport 13 passed, 0 failed. The new substage and paired comparison diagnostics were separately executed successfully. PROPTEST_CASES=1024. No changes to Ballistic or Process; no Linux/macOS rerun for this revision.
