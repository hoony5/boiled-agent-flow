# Typed retrieval boundary, canonical streaming digest and XML guard verification

Baseline: `017497c0fc224dd147011959156a755bdf2c7efc`.

## Adopted changes

SQL candidates retain typed scalar columns and owned strings during native ranking and sorting. Heading/facet JSON values retain the previous decoding and validation order. The public candidate API still returns the original JSON shape. Native candidates that survive diversity selection are materialized one at a time into the same guard and verified-context assembly path. ASCII strings already lowercase can be borrowed; Unicode normalization and scoring weights are unchanged. The v1/v2 formats, SQL queries, ordering, roots, source pins, context budget and public C ABI remain unchanged.

The canonical writer now targets either the original byte vector or an 8192-byte buffered SHA-256 sink. The journal segment digest check uses the latter. It still checks every value, preserves canonical number spelling, ordering and error precedence, and checks the same byte limit after writing. The sink retains no serialized document and does not weaken digest verification.

The XML report guard reuses the existing Aho–Corasick dependency to match the same two forbidden markers case-insensitively for NUL-free inputs, without an input-sized normalized copy. Inputs containing NUL retain the original normalize-and-window path. Two experimental NUL paths were rejected for latency regressions. The parser configuration and size checks are unchanged.

## RAG CLI comparison

macOS ARM64, Rust 1.98.1, 31 alternating measured pairs after two warmups per arm. Actual generated source files and a v1 SQLite store; all complete response values matched. The candidate used for this comparison precedes only the final restoration of the unrelated XML NUL fallback. Binary pins are recorded in the raw receipt.

| Case | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|
| guards_0_budget_16000 | 8.379 | 8.159 | 1.03x | 8.518 | 8.282 |
| guards_0_budget_36000 | 8.986 | 8.781 | 1.02x | 9.147 | 8.990 |
| guards_0_budget_512 | 6.673 | 6.480 | 1.03x | 8.054 | 8.295 |
| guards_1_budget_16000 | 10.279 | 10.038 | 1.02x | 11.591 | 12.079 |
| guards_1_budget_36000 | 12.226 | 12.030 | 1.02x | 12.941 | 12.910 |
| guards_1_budget_512 | 7.899 | 7.701 | 1.03x | 7.988 | 7.820 |
| guards_2_budget_16000 | 11.492 | 11.297 | 1.02x | 11.721 | 11.601 |
| guards_2_budget_36000 | 13.389 | 13.259 | 1.01x | 14.405 | 13.569 |
| guards_2_budget_512 | 9.060 | 8.867 | 1.02x | 9.177 | 8.974 |
| whole_source_chunks | 4.587 | 4.606 | 1.00x | 5.006 | 4.858 |

Median improvement is modest, and the whole-source case is essentially unchanged; some tails regress. No universal search or process-memory speedup is claimed. [Raw CLI samples](native-v0220-typed-search-cli.json).

## Streaming canonical digest

Same-process comparison: 21 alternating pairs, two warmups. Buffered reference is SHA-256 of the same current canonical writer output. Every digest equals the reference.

| Case | Canonical bytes | Hashes per sample | Before p50 ms | Streaming p50 ms | Before p95 ms | Streaming p95 ms |
|---|---:|---:|---:|---:|---:|---:|
| small | 79 | 1000 | 0.6955 | 0.6050 | 0.7273 | 0.6244 |
| integers | 588891 | 1 | 3.0015 | 3.3373 | 3.0175 | 3.3559 |
| objects | 2014075 | 1 | 8.8295 | 10.0174 | 9.6945 | 10.8522 |

Large digest latency regresses, in exchange for bounded serialization storage. [Raw digest timing](native-v0220-streaming-digest.json).

Seven alternating fresh-process allocation pairs after one warmup; input construction excluded. Both arms use the same executable and fixture, the buffered arm hashes a full byte vector, the streaming arm hashes the canonical output incrementally. Rust System allocator requested-live deltas exclude the existing input, SQLite allocations and allocator overhead. Output digests matched. The probe precedes only the final unrelated XML NUL fallback restoration.

| Objects | Allocation calls before / after | Reallocations before / after | Requested bytes before / after | Additional peak requested live bytes before / after |
|---:|---:|---:|---:|---:|
| 20000 | 2 / 2 | 18 / 0 | 4,194,360 / 8,256 | 2,097,216 / 8,192 |
| 50000 | 2 / 2 | 20 / 0 | 16,777,272 / 8,256 | 8,388,672 / 8,192 |

The approximately 1024x decrease at 50000 objects concerns additional requested live allocation bytes, not total process memory. [Raw allocator receipts](native-v0220-streaming-digest-allocation.json).

## XML guard microbenchmark

Final implementation, 21 alternating measured pairs after two warmups. This times the guard only, not XML parsing. The NUL-interleaved fallback is intentionally the previous implementation.

| Input | Bytes | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|---:|
| ordinary | 1840000 | 2.9228 | 1.0234 | 2.86x | 4.5559 | 1.7499 |
| text | 2000000 | 2.8385 | 0.1031 | 27.52x | 2.8705 | 0.1076 |
| nul_interleaved | 1800000 | 1.5553 | 1.5562 | 1.00x | 1.5665 | 1.5665 |

[Raw XML guard timing](native-v0220-xml-guard.json).

## Verification scope

Differential search tests build actual v1 and v2 indexes; compare the previous JSON ranking/assembly path against the typed path across budgets, owner/dimension filters, aliases, empty results and invalid heading JSON. Canonical properties compare the previous writer and the streaming digest, including numeric spellings, nesting and size limits. XML properties compare the exact previous rejection language, including NUL insertion and case variations.

No SQL delta mutation, persistent cache, Journal snapshot/delta clone removal, provider aggregation rewrite, or ranked per-callsite top-50 trace was implemented. The prior-index trust and canonical rowid order constraints remain unchanged. No model/provider network calls or schema changes.

## Reproduction

```sh
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib typed_retrieval_tests
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib canonical_digest_comparison -- --ignored --nocapture
cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib xml_guard_comparison -- --ignored --nocapture
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example native_comparison -- --rag-guards BASELINE_EVIDENCE CANDIDATE_EVIDENCE
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example allocation_probe -- hash-buffered 50000
cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example allocation_probe -- hash-streaming 50000
```


## Final release regression

Locked offline release, PROPTEST_CASES=1024. The five changed Rust files match between macOS and Windows after LF normalization.

| Platform | Evidence | Transport | Failed |
|---|---:|---:|---:|
| macOS ARM64 (Rust 1.98.1) | 124 | 15 | 0 |
| Windows x64 (focused retrieval, guard, canonical and JSON-policy suites) | 14 | not rerun | 0 |

Total 153 passed, zero failed in the final suites. The initial nonempty search fixture omitted enough query weight to pass the existing threshold; it was corrected without changing that threshold. The shared macOS target produced E0308 serde_json type identity errors when rebuilding examples after Transport; cargo tree showed one serde_json version. A fresh Evidence-only target successfully built the binary and both examples without source changes. Final executable SHA-256: `b149becaf783e49420a6f3a93e734136accf214f505a4f846003cd62e27e7868`. The exact stale-artifact mechanism was not proven. Linux, Ballistic and Process were not rerun in this revision.
