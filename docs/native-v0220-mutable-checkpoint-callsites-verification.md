# Mutable verified v2 suffix, pinned checkpoint recovery and allocation stacks

Baseline: f5a415a631c085dd02d933863b8ed77ed044e6ba.

## Runtime and trust contracts

VerifiedPrefixIndex retains the longest identical freshly verified ordered prefix. The explicit replace_suffix_and_publish operation supports changed, inserted, deleted and reordered main sources. Changed source pins and roots must still validate. FTS delete commands use the original indexed content before dependent relations, facets, projections and canonical chunks are removed. The suffix is regenerated in canonical manifest order, with the same source/chunk rowids and logical rows as a fresh v2 build. Cumulative per-source receipts preserve the actual Writer statistics. A zero-length reusable prefix is replaced with a fresh private instance rather than deleting every old posting. The previous append_and_publish method still rejects changed or shortened prefixes. Attachments are excluded. The private transaction and existing checked backup publication preserve the previous published index on suffix failure. After a private commit followed by publication failure, retry the complete manifest.

Checkpoint export creates a new complete SQLite backup and returns a separately serializable receipt. PinnedCheckpoint requires the independently trusted receipt SHA-256 and exact producer build identity supplied by the host. The producer identity is a caller-supplied trusted pin, not automatic remote attestation. The receipt binds the database digest/length, producer pin, schema and parser/facet versions, ordered source manifest and statistics. Restore checks receipt bytes before decoding, freshly verifies all current sources, copies the checkpoint into a private file while streaming its SHA-256, and opens SQLite only after matching the authenticated database bytes. The private copy is checked for schema, foreign keys, FTS integrity and manifest/rowid consistency. No public index is imported as authority. Export syncs the backup file and publishes without clobbering; it does not guarantee power-loss durability of the directory entry or atomicity of the host receipt store. The host must retain the trusted receipt pin separately, reject stale receipts according to its own generation policy, and fall back to a fresh rebuild when the pin, producer, sources or manifest differ. This is not protection from a malicious process with unrestricted access to the cooperating host.

Limits: private SQLite page budget 1 MiB–8 GiB, at most 50,000 sources, 64 MiB manifest payload, receipt byte limit 128 MiB. These are not whole-process memory or total disk bounds. A restore may transiently hold decoded receipt and private DB; checkpoint and published files can coexist. A large changed suffix may grow the SQLite file, and deletion does not imply compaction.

Journal file replay now consumes bounded lines from a guarded reader, with a reusable line buffer instead of retaining the entire input file. The file is fully drained and checked even when parsing fails, preserving the prior file-boundary error precedence. No partial observer output is released. The byte-slice entrypoint and file entrypoint share the fold logic. A single large record can still require a large line buffer, and the final patch and optional event list remain resident.

RAG uses a sorted vector for its request-local verified-source cache. Borrowed Path/str comparisons preserve the old PathBuf and digest identity semantics; cache hits need no temporary owned lookup key. Context limits bound the number of accepted rows. Original per-request source verification, content spans and digest checks are retained. No schema, C ABI, network, Python or registry dependency change.

## Mutable suffix timing

macOS ARM64, Rust 1.98.1, locked release, 500 generated actual source files. Five alternating pairs after one warmup. Both arms check current sources and publish complete indexes; complete logical table sets, statistics and query fixture responses match. Initial private prefix construction excluded. The first experiment always deleted the old suffix; the final implementation creates a new private DB when no prefix is reusable. Both raw experiments retained.

| Case | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|
| late_edit | 332.578 | 130.208 | 2.55x | 339.681 | 134.713 |
| mid_edit | 335.741 | 379.343 | 0.89x | 351.851 | 412.401 |
| early_edit | 331.417 | 366.471 | 0.90x | 369.896 | 402.121 |
| delete_tail | 360.421 | 159.887 | 2.25x | 378.980 | 195.169 |

| Case | Fresh index bytes | Suffix index bytes |
|---|---:|---:|
| late_edit | 16,936,960 | 16,977,920 |
| mid_edit | 16,961,536 | 17,309,696 |
| early_edit | 16,961,536 | 16,961,536 |
| delete_tail | 15,187,968 | 16,912,384 |

Only late edits and tail deletions show substantial speedups. Earlier edits can cost more than fresh rebuilds. The zero-prefix change reduces the original all-row deletion overhead, but private backup overhead remains. No automatic general crossover threshold is inferred. [Initial experiment](native-v0220-mutable-suffix-initial.json), [final experiment](native-v0220-mutable-suffix-final.json).

## Journal and RAG CLI timing

Fifteen alternating measured pairs for journal/provider cases, and the existing 31-pair RAG guard harness. Complete response values match. The balanced journal fixture has 128 records of 128 tasks each. Shared host; measurements include startup, decoding, actual file reads and response encoding. No universal latency gain is claimed.

| Case | Before p50 ms | After p50 ms | Speedup | Before p95 ms | After p95 ms |
|---|---:|---:|---:|---:|---:|
| journal_12000_false | 55.930 | 57.062 | 0.98x | 75.365 | 101.611 |
| journal_12000_true | 138.818 | 137.919 | 1.01x | 173.242 | 157.391 |
| journal_2000_false | 11.861 | 11.844 | 1.00x | 12.393 | 12.080 |
| journal_2000_true | 18.423 | 18.524 | 0.99x | 19.924 | 19.360 |
| journal_balanced_128x128 | 93.452 | 93.974 | 0.99x | 107.841 | 112.249 |
| provider_2000 | 13.484 | 12.570 | 1.07x | 14.840 | 15.099 |
| provider_20000 | 47.116 | 48.605 | 0.97x | 56.124 | 54.362 |
| guards_0_budget_16000 | 12.830 | 14.904 | 0.86x | 18.984 | 17.637 |
| guards_0_budget_36000 | 13.938 | 15.637 | 0.89x | 20.744 | 25.072 |
| guards_0_budget_512 | 10.998 | 9.892 | 1.11x | 14.288 | 13.305 |
| guards_1_budget_16000 | 17.389 | 17.323 | 1.00x | 22.221 | 23.689 |
| guards_1_budget_36000 | 18.381 | 19.580 | 0.94x | 24.023 | 23.423 |
| guards_1_budget_512 | 13.991 | 14.332 | 0.98x | 20.706 | 17.714 |
| guards_2_budget_16000 | 18.142 | 16.578 | 1.09x | 26.282 | 21.093 |
| guards_2_budget_36000 | 19.067 | 18.638 | 1.02x | 25.699 | 25.853 |
| guards_2_budget_512 | 15.619 | 14.623 | 1.07x | 19.621 | 20.539 |
| whole_source_chunks | 4.997 | 5.018 | 1.00x | 6.436 | 6.631 |

Journal latency is substantially unchanged on these fixtures. Some RAG conditions regress, including no-guard 16KB and 36KB contexts; retain the measured regressions rather than claim a universal improvement. [Journal CLI samples](native-v0220-journal-stream-cli.json), [RAG CLI samples](native-v0220-borrowed-source-cache-cli.json).

## Journal file allocation requests

Seven alternating fresh-process pairs after one warmup, same probe source built against each revision. Fixture creation excluded; complete result hashes match. Counts and requested live bytes cover the Rust System allocator, not process RSS or SQLite C allocations.

| Events | Allocation calls before / after | Reallocations before / after | Requested bytes before / after | Additional peak live bytes before / after |
|---:|---:|---:|---:|---:|
| 128 | 204,063 / 204,064 | 0 / 2 | 31,397,946 / 28,223,626 | 28,442,966 / 25,244,070 |
| 16 | 25,499 / 25,500 | 0 / 2 | 3,913,471 / 3,574,012 | 3,563,752 / 3,199,717 |

The balanced 128-record case reduces additional requested live peak by about 11.2%. [Raw allocator measurements](native-v0220-journal-stream-allocation.json).

## Allocation-call-stack ranking

The opt-in macOS diagnostic captures successful Rust allocator calls with up to 20 native stack frames in a fixed 8192-slot table. It is not a production allocator or a latency benchmark. Nine generated fixtures, one diagnostic run each, 994 observed stack groups. All per-fixture counts and bytes reconcile with the independent allocator counters; zero dropped records. Executable-relative addresses omit non-executable image frames; top groups are symbolized using atos. Counts aggregate the chosen fixture sizes, not an actual traffic mix. Truncated stack groups are not equivalent to every distinct source-language callsite. The profiling executable is built with frame pointers and debug info and precedes only the test-only Cache::len helper.

| Workload | Groups | Allocations | Reallocations | Requested bytes |
|---|---:|---:|---:|---:|
| dense | 39 | 700,050 | 1 | 68,928,211 |
| hash-streaming | 2 | 2 | 0 | 8,256 |
| journal-file | 39 | 204,064 | 2 | 28,223,626 |
| journal-quiet | 37 | 214,576 | 0 | 20,875,839 |
| parse | 98 | 72,044 | 2,048 | 8,014,433 |
| provider-aggregate | 136 | 132 | 4 | 9,886 |
| rag-rebuild | 259 | 26,840 | 6,385 | 3,509,410 |
| rag-search | 315 | 26,912 | 577 | 2,982,963 |
| rank | 69 | 11,847 | 1,579 | 4,646,213 |

Total: 1,267,063 allocation/reallocation requests and 137,198,837 requested bytes. [All normalized stack groups and top 50 rankings by bytes and call count](native-v0220-allocation-callsites.json). The following table lists the largest 50 groups by requested bytes; exact symbols and offsets are in the JSON.

| Rank | Fixture | Requested bytes | Calls | First source locations (leaf outward) |
|---:|---|---:|---:|---|
| 1 | dense | 63,200,632 | 100,001 | entry.rs:452, lib.rs:305, sse.rs:86, allocation_probe.rs:296, backtrace.rs:172 |
| 2 | journal-file | 10,354,688 | 16,384 | entry.rs:452, entry.rs:0, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 3 | journal-file | 10,354,688 | 16,384 | entry.rs:452, entry.rs:0, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 4 | journal-quiet | 8,236,856 | 13,033 | entry.rs:452, entry.rs:0, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 5 | journal-quiet | 7,584,000 | 12,000 | entry.rs:452, entry.rs:0, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 6 | dense | 2,700,018 | 200,001 | lib.rs:75, lib.rs:257, lib.rs:305, sse.rs:86, allocation_probe.rs:296 |
| 7 | parse | 2,528,000 | 4,000 | map.rs:1714, markdown.rs:89, markdown.rs:352, allocation_probe.rs:276, backtrace.rs:172 |
| 8 | dense | 2,400,012 | 300,002 | allocation_probe.rs:66, lib.rs:305, sse.rs:86, allocation_probe.rs:296, backtrace.rs:172 |
| 9 | journal-file | 1,949,696 | 32,768 | lib.rs:75, lib.rs:257, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 10 | rank | 1,900,544 | 512 | mod.rs:669, string.rs:3372, mod.rs:1665, fmt.rs:655, retrieval.rs:237 |
| 11 | journal-quiet | 1,536,000 | 12,000 | mod.rs:188, lib.rs:168, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 12 | journal-file | 1,467,504 | 2,322 | allocation_probe.rs:66, map.rs:1052, iterator.rs:2671, journal.rs:92, journal.rs:254 |
| 13 | journal-file | 1,375,232 | 2,176 | entry.rs:460, entry.rs:0, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 14 | journal-quiet | 1,168,568 | 1,849 | entry.rs:460, entry.rs:0, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 15 | journal-quiet | 1,162,533 | 26,049 | lib.rs:75, lib.rs:257, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 16 | journal-file | 1,048,576 | 128 | strict_json.rs:176, journal.rs:251, journal.rs:189, journal.rs:179, allocation_probe.rs:111 |
| 17 | rank | 950,272 | 512 | str.rs:436, skill_rank.rs:0, allocation_probe.rs:258, backtrace.rs:172, rt.rs:206 |
| 18 | rank | 950,272 | 512 | mod.rs:669, string.rs:3372, mod.rs:1685, fmt.rs:655, retrieval.rs:237 |
| 19 | parse | 672,000 | 4,000 | markdown.rs:89, markdown.rs:352, allocation_probe.rs:276, backtrace.rs:172, rt.rs:206 |
| 20 | parse | 632,000 | 1,000 | map.rs:1714, markdown.rs:89, markdown.rs:352, allocation_probe.rs:276, backtrace.rs:172 |
| 21 | parse | 632,000 | 1,000 | map.rs:1714, markdown.rs:352, allocation_probe.rs:276, backtrace.rs:172, rt.rs:206 |
| 22 | parse | 616,000 | 1,000 | markdown.rs:352, allocation_probe.rs:276, backtrace.rs:172, rt.rs:206, rt.rs:171 |
| 23 | parse | 544,000 | 1,000 | map.rs:1052, markdown.rs:157, markdown.rs:323, markdown.rs:405, markdown.rs:365 |
| 24 | rag-rebuild | 522,240 | 960 | map.rs:1052, markdown.rs:157, markdown.rs:323, markdown.rs:405, markdown.rs:365 |
| 25 | dense | 488,890 | 100,000 | number.rs:752, lib.rs:118, lib.rs:305, sse.rs:86, allocation_probe.rs:296 |
| 26 | parse | 480,000 | 3,000 | markdown.rs:155, markdown.rs:323, markdown.rs:405, markdown.rs:365, markdown.rs:352 |
| 27 | rag-rebuild | 345,600 | 2,160 | markdown.rs:155, markdown.rs:323, markdown.rs:405, markdown.rs:365, allocation_probe.rs:153 |
| 28 | parse | 342,720 | 8 | allocation_probe.rs:66, mod.rs:564, mod.rs:188, markdown.rs:405, markdown.rs:365 |
| 29 | rag-search | 323,584 | 512 | map.rs:1052, de.rs:1447, de.rs:1436, de.rs:2513, retrieval.rs:531 |
| 30 | rank | 323,584 | 512 | map.rs:1052, skill_rank.rs:123, allocation_probe.rs:258, backtrace.rs:172, rt.rs:206 |
| 31 | rag-rebuild | 322,560 | 160 | allocation_probe.rs:66, mod.rs:564, mod.rs:188, markdown.rs:405, markdown.rs:365 |
| 32 | journal-file | 311,296 | 49,152 | allocation_probe.rs:66, lib.rs:146, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 33 | journal-quiet | 296,548 | 51,081 | allocation_probe.rs:66, lib.rs:146, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 34 | journal-file | 278,824 | 383 | map.rs:1052, iterator.rs:2671, journal.rs:92, journal.rs:254, journal.rs:189 |
| 35 | rag-rebuild | 276,480 | 2,160 | allocation_probe.rs:66, store.rs:423, allocation_probe.rs:153, backtrace.rs:172, rt.rs:206 |
| 36 | parse | 256,000 | 1,000 | mod.rs:669, string.rs:3372, mod.rs:1685, fmt.rs:655, markdown.rs:317 |
| 37 | rag-rebuild | 245,760 | 960 | mod.rs:669, string.rs:3372, mod.rs:1685, fmt.rs:655, markdown.rs:317 |
| 38 | rag-rebuild | 225,280 | 880 | allocation_probe.rs:66, mod.rs:564, mod.rs:669, ser.rs:191, impls.rs:440 |
| 39 | journal-file | 212,992 | 32,768 | allocation_probe.rs:66, lib.rs:146, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 40 | journal-quiet | 211,120 | 290 | entry.rs:460, entry.rs:0, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 41 | journal-quiet | 192,000 | 36,000 | lib.rs:75, lib.rs:257, lib.rs:168, lib.rs:151, strict_json.rs:14 |
| 42 | journal-file | 186,368 | 256 | entry.rs:460, entry.rs:0, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 43 | journal-file | 180,224 | 16,384 | allocation_probe.rs:66, lib.rs:146, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 44 | rag-search | 177,408 | 6 | allocation_probe.rs:66, mod.rs:564, mod.rs:669, retrieval.rs:1223, allocation_probe.rs:147 |
| 45 | parse | 168,000 | 1,000 | markdown.rs:89, markdown.rs:352, allocation_probe.rs:276, backtrace.rs:172, rt.rs:206 |
| 46 | rag-search | 161,792 | 256 | map.rs:1052, de.rs:1447, de.rs:2513, retrieval.rs:531, retrieval.rs:549 |
| 47 | rag-search | 161,792 | 256 | map.rs:1052, de.rs:1447, de.rs:1436, de.rs:2513, retrieval.rs:531 |
| 48 | rag-search | 161,280 | 6 | allocation_probe.rs:66, mod.rs:564, mod.rs:188, retrieval.rs:1218, allocation_probe.rs:147 |
| 49 | journal-quiet | 156,000 | 24,000 | allocation_probe.rs:66, lib.rs:146, lib.rs:151, strict_json.rs:14, journal.rs:244 |
| 50 | journal-quiet | 143,300 | 13,033 | allocation_probe.rs:66, lib.rs:146, lib.rs:151, strict_json.rs:14, journal.rs:244 |

The largest group (dense SSE) is the BTreeMap insertion in boiled_json_input canonical_projected called by Frames::finish_frame: 100,001 allocations, 63,200,632 requested bytes. The largest RAG search group is JSON decoding through SqlHit::read (323,584 bytes). These provide measured next targets, not a recommendation to remove validation.

## Release regression

Locked offline release, PROPTEST_CASES=1024. Twelve changed Rust source/test/example files match between macOS and Windows after LF normalization; five runtime source hashes match the exact Windows-staged Linux snapshot.

| Platform | Evidence | Transport | Ballistic | Process | Failed |
|---|---:|---:|---:|---:|---:|
| macOS ARM64, Rust 1.98.1 | 136 | 15 | 26 | 2 | 0 |
| Windows x64, Rust 1.94.1 (focused) | 12 | not rerun | not rerun | not rerun | 0 |
| Linux x64, Rust 1.100.0 (focused, isolated Docker) | 12 | not rerun | not rerun | not rerun | 0 |

Total 203 passed, zero failed. Manual diagnostics excluded from default suites and executed separately on macOS. The Windows and Linux focused runs cover six prefix/checkpoint, four aggregate/journal and two guarded stream tests. Initial compile checks corrected SQLite signed integer handling in the existing prefix design and a missing test-only Cache::len method; final suites passed. Evidence executable bytes 4,597,312 to 4,597,408 (+96). Candidate SHA-256 7dc5767932bda6c30ca0a6b7758062129169312d6a4db40fd31d90adbe458d2e. No controlled build-speed comparison or real provider/network calls.

## Reproduction

    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --test prefix_index
    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --test prefix_index mutable_suffix_comparison -- --ignored --nocapture
    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --test aggregate_ownership
    cargo test --release --locked --offline --manifest-path native/evidence/Cargo.toml --lib guarded_stream_tests
    cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example native_comparison -- --journal-aggregate BASELINE_EVIDENCE CANDIDATE_EVIDENCE
    cargo run --release --locked --offline --manifest-path native/evidence/Cargo.toml --example allocation_probe -- journal-file 128

Build the exact same allocation_probe.rs and support/aggregate.rs and support/callsites.rs against the baseline for allocation comparison. To capture stacks on macOS, build allocation_probe with CARGO_PROFILE_RELEASE_STRIP=false, CARGO_PROFILE_RELEASE_DEBUG=1, RUSTFLAGS="-Cforce-frame-pointers=yes" and a separate CARGO_TARGET_DIR; append --callsites to its fixture arguments. Fixture cases: dense 100000, hash-streaming 20000, journal-file 128, journal-quiet 12000, parse (1000-section Markdown file), provider-aggregate 20000, rag-rebuild 80, rag-search 80, rank 512. Symbolize main-image addresses with atos -o EXECUTABLE -l IMAGE_LOAD_ADDRESS; retain relative PCs and rank by requested bytes or allocation+reallocation count. No Python runtime dependency.
