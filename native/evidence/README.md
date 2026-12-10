# Native Evidence RAG, QA and Paired Evaluation

Build from the repository root (Rust 1.89 or newer):

```sh
cargo build --release --locked --manifest-path native/evidence/Cargo.toml
cargo test --release --locked --manifest-path native/evidence/Cargo.toml
```

The `boiled-evidence` executable (with `.exe` on Windows) accepts one UTF-8 JSON request on stdin and emits one JSON response. Exit status 0 means `ok: true`; 2 means an invalid request or execution error. A QA result may report failed checks with `ok: true`; always inspect `result.failed`. No Python interpreter, model, provider key or network is needed at runtime. SQLite FTS5 is bundled at build time.

Use `native/evidence/target/release/boiled-evidence < request.json` in a shell with stdin redirection. PowerShell: `Get-Content request.json -Raw -Encoding UTF8 | & ./native/evidence/target/release/boiled-evidence.exe` (use a UTF-8 native-command pipeline).

## Request contracts

All paths below are illustrative; substitute approved local paths. Supply an explicit source root and the actual SHA-256 pin for each trusted document or QA input. Use a separate, derived index destination, never an original source path. The caller must authorize all paths.

| Operation | Request fields besides `op` |
|---|---|
| `parse_markdown` | `path`, `expected_sha`, `roots` |
| `rag_build` | `db`, `entries` (each `name`, `path`, `sha256`; optional `references`), `roots` |
| `rag_build_v2` | Same fields as `rag_build`; explicitly create/rebuild a v2 external-content index |
| `rag_search` | `db`, `question`, `roots`; optional `owners`, `dimensions`, `budget_bytes`, `aliases`, `ignored_terms` |
| `rag_info` | `db` |
| `rag_verify` | `db`, `roots` |
| `verify_chunk` | `hit`, `roots` |
| `qa_declarative` | `workspace`, `rubric_file`, `rubric_sha`, `case_id`, `required` (exact IDs) |
| `qa_report` | `report_file`, `report_sha`, `case_id`, `required`, `fmt` (`junit` or `trx`) |
| `qa_counts` | `raw_base64`, `fmt` |
| `paired_compare` | `suite_file`, `suite_sha256` (pinned manifest v1/v2) |
| `paired_fixture` | `out` (new directory; synthetic data only) |
| `artifact_receipt` | `run`, `relative` (under run/artifacts) |
| `artifact_read` | Same inputs; returns receipt and exact bytes in raw_base64 |

For example:

```json
{"op":"rag_search","db":"local-index.sqlite3","question":"rollback verification","roots":["./approved-docs"],"dimensions":["verification"],"budget_bytes":8000}
```

The declarative rubric is `benchmark-declarative-qa.v1`, with a `cases` map keyed by case ID. Each case holds checks with `id`, relative `path`, `operator` (`exists`, `contains`, `exact_text`), and `expected`. Keep the pinned rubric outside the worker workspace. The report evaluator accepts already-produced XML; it does not execute tests or authenticate the producer. Neither operation establishes independent product QA.

## Runtime contracts (v0.8.0)

| Operation | Request fields besides op |
|---|---|
| dependency_validate | tasks: map of task ID to object with depends_on string array |
| fence_new_body | queue, task, slot, inbox, definition, nonce (32 lowercase hex characters supplied by host) |
| fence_seal | body, canonical (legacy UTF-8 canonical JSON string for that exact body) |
| fence_validate / fence_is_current | queue, ticket, canonical (validation: ticket body; current check: current assignment body) |
| fence_matches_claim / fence_has_assignment | row and ticket, or row only |
| fence_require_actor | queue, actor |
| journal_verify | record: {canonical,digest}, count, previous |
| journal_fold | seq, previous, has_state, records: array of {canonical,digest} |
| task_transition | action, status, enabled, attempts, max_attempts, ready, blocked, managed_active_relay |

For JSON CLI journal requests, canonical is the exact event body serialized as a JSON string with the digest field omitted. The original host byte format (UTF-8, sorted keys, compact separators) remains the contract. For ABI batch ingestion, evidence_journal_fold accepts the same envelope without op, with canonical supplied as a raw JSON object rather than an escaped string. Both paths verify the same digest and return seq, last_digest, has_state, snapshot and patch. A snapshot replaces the prior state; a delta merges task rows and replaces component overrides if present. Fold at most 128 records and 8 MB of canonical bytes per call. The ABI host must rebuild the v0.8.0 library before using the new export.

The seven task_transition actions are enable, disable, start, pause, resume, block and retry. Readiness, managed active relay and all authority are host-supplied facts. Returned status, enabled and attempts are pure results, not side effects. Submission, approval and resource admission remain host-owned. See v0.10.0 storage primitives below for separate file and lock operations.

## Skill ranking and progress (v0.9.0)

| Operation | Request fields besides op |
|---|---|
| skill_rank | hits, tokens, owners, weak_terms, technologies, penalty_technologies, families, dimensions, phase_dimension, cross_domain, has_job |
| metric_project | metric, observations |
| metrics_project | metrics (up to 24), observations (map from metric ID to observation array) |
| task_readiness | enabled, dependencies: [{id,verified}], components: [{id,enabled,available}] |
| mission_progress | tasks: [{stage,acceptance,passed_ac,verified}] |
| milestone_rollup | leaves: [{verified,proofs}] |

Ranking accepts up to 512 candidates and 33 tokens. Each candidate includes chunk_id, skill_name, heading_path, description, content and a facets object. Supply the approved owner vocabulary, weak terms, technical vocabularies and families; no internal role catalog is embedded. phase_dimension is nullable. The result contains only original candidate index, retrieval_score and matched_terms, preserving the caller's original source records. Lexical matches do not establish semantic applicability or authority. Candidate acquisition and source verification remain the caller's responsibility.

Numeric metrics use kind (counter/gauge/ratio), operator (>= or <=), target and minimum_samples; counters sum delta, gauges use the latest value and sample_count, ratios aggregate numerator/denominator. Absent observations remain unknown. A local numeric pass is not independent QA. Mission completion requires exact accepted counts and all tasks verified, even when completion_pct rounds to 100. Waypoint proofs are integer percentages from 0,20,40,60,80,100. The final waypoint counts only host-verified leaves. Neither the readiness nor the progress operation grants any execution or acceptance permission.

## Owned I/O and journal storage (v0.10.0)

| Operation | Request fields besides op |
|---|---|
| owned_inspect | path; returns null for a missing file or an opaque identity stamp |
| owned_read | path, maximum (bytes, at most 10,000,000); returns base64 bytes |
| owned_create | path, raw_base64; exclusive creation, sync, return stamp |
| owned_publish | path, expected (destination stamp or null), pending (stamp of path.pending) |
| journal_parts | run, max_segments (at most 1024) |
| journal_part_exists | path |
| journal_rotate | run, seq, needed (bytes), segment_bytes, max_segments |
| journal_append | run, raw_base64 (one LF-terminated event, at most 600,000 bytes) |

The caller holds its authorized single-writer lock across state inspection, event rotation/append, and state publication. These operations preserve the supplied bytes; they do not canonicalize or authenticate the event. A state file is written to path.pending by owned_create, then published only if both stamps still match. New destinations and archive rotation use no-clobber publication. Failed publication leaves the pending source for explicit recovery. File content is synced before successful return, but power-loss/directory persistence and hostile concurrent writer guarantees are outside this contract. File size is limited and owned file aliases/hardlinks and direct linked paths are refused.

ABI additions (same loaded library, UTF-8 JSON input):
- evidence_owned_read(input,len,output_len) returns a length-delimited buffer, byte 0 followed by data or byte 1 followed by a UTF-8 error. Free once with evidence_buffer_free(pointer,length). Do not use a C-string read for binary data.
- For artifacts, send `{"run":"...","relative":"..."}` instead of path/maximum, optionally with `expected` (the complete path/size/sha256 receipt) and `strict_json:true` (JSON object, at most 2,000,000 bytes). The successful payload contains 64 ASCII SHA-256 hex bytes followed by the exact artifact bytes (at most 10,000,000 bytes). The receipt and validation refer to the same read, not a subsequent reopening. Rebuild the library before using the artifact request; the existing path/maximum and JSON CLI contracts remain supported.
- evidence_lock_request(input,len) accepts {"action":"acquire","run":...,"timeout_ms":...} (1..30000) or {"action":"release","handle":...}. It returns the existing JSON envelope and must be freed with evidence_free. A successful acquisition retains an actual OS file lock until release or process termination. Handles are process-local, not authentication. These functions are ABI-only; a one-shot CLI cannot retain a lock across processes. Rebuild the library before using the new exports.

The Rust library does not grant authorization or apply recovery. General host-object serialization remains a compatibility responsibility; see the v0.11.0 native strict JSON and verified segment replay operations below.

## Strict JSON and provider guards (v0.11.0)

| Operation | Request fields besides op |
|---|---|
| json_canonical | raw_base64 (UTF-8 JSON); returns raw_base64 and sha256 |
| json_strict_object | raw_base64; returns validated JSON object |
| journal_fold_segment | path, seq, previous, has_state, observe |
| provider_settings_validate | config, providers (approved names), fixture_provider |
| session_limits_validate | provider, maximum (positive integer or null), providers |
| session_budget_validate | entries, provider, maximum, ticket (optional) |
| reserved_call_config | config, providers |
| reserved_call_validate | entries, ticket, provider, attempts |
| cache_usage_summary | rows, unit |

JSON canonicalization uses sorted Unicode keys, compact separators, UTF-8 and the previous host finite-binary64 decimal convention (including negative zero and exponent spelling). It rejects duplicate keys, nonfinite values, invalid Unicode, more than 128 nesting levels, integers longer than 4,300 digits and documents over 10,000,000 bytes. This is a bounded legacy compatibility codec, not RFC 8785 or a proof of equality for all possible floats. The owned-read ABI accepts strict_json=true to validate a JSON object while returning its original bytes.

The shared internal `boiled-json-input` parser also rejects duplicate decoded keys (including equivalent escaped names) in ordinary requests, direct lock/read ABI requests, pinned canonical journal and fencing records, and QA/paired manifests. These paths retain their existing byte bounds and number representation; legacy canonical normalization remains a distinct numeric operation. Journal record hashes are still checked against the original bytes, not a rewritten serialization. A previously accepted ambiguous document is now rejected rather than interpreted with a last-key-wins rule.

A segment fold reads at most 5,000,000 bytes of owned LF-delimited journal data and verifies sequence, prior digest and original canonical event hash before folding. It returns seq, last_digest, has_state, snapshot, patch and events. events is empty unless observe=true; the caller delivers callbacks only after the segment verifies. The existing canonical-string and raw-batch APIs remain available. The host still generates new event bytes and handles recovery.

Provider settings validate supported provider, positive optional resource ceilings and live/cost acknowledgement. Session policy checks a frozen provider/limit revision and a unique claim. Reserved calls require a single matching pinned reservation and no prior attempt for that claim/generation. The caller must supply its own authenticated policy and journal evidence; no live request, key, model execution, automatic retry, or tariff table is included. Cache usage reports weighted token and row hits; unknown or inconsistent observations never become zero-valued evidence, and invoice_verified is always false.

## Provider response, cost and attempt contracts (v0.12.0)

| Operation | Request fields besides op |
|---|---|
| provider_model_matches | actual, expected |
| provider_response_completed | status, actual, expected |
| provider_single_call | status, model, expected_model, tool, calls: [{name,call_id}], optional requested_effort, actual_effort |
| provider_artifact_scope | stage, path, keys, typed, args_object, content_object, content_string, content_nonempty |
| provider_advisory_text | response (status, model, output), model, output_limit (bytes) |
| provider_failure_log | path (owned UTF-8 JSONL log, up to 1,000,000 bytes) |
| provider_failure_code | rows |
| provider_cost_summary | usage, tariff (five decimal strings or null), ttl, elapsed_ms |
| provider_stage_ready | row_status, queue, ticket |
| provider_stage_allowed | stage, allowed, relay_exit |
| provider_attempt_fresh | prior, current (id and workspace) |
| provider_attempt_pending | attempts, generation |
| provider_attempt_totals | groups (arrays of attempt status records) |
| provider_call_cap / provider_parallel_cap | count, maximum (positive integer or null) |

A response model matches the approved exact model or its hyphen-suffixed version, and a completed single-call result must contain one approved tool and a nonempty string call ID. The scope operation consumes facts derived from strictly parsed actual arguments, requires the exact path/content keys and approved path, and checks content type/nonemptiness. It does not parse or write the artifact by itself. The host must derive these facts from actual content, not untrusted declarations. Single-call content is retained by the host so the JSON ABI byte limit is not an implicit model output ceiling. Batch extraction has its existing explicit byte budget and accepts only advisory output_text messages and ignorable reasoning records, never function calls.

Cost rates are ordered ordinary input, cached read, 30-minute cache write, 12-hour cache write, output, in USD per million tokens. Rates are nonnegative decimal strings with at most nine digits on each side of the decimal point. Internally rates are integer billionths, and estimated amounts are rounded once to eight decimal places, ties to even. Usage is accepted only for valid integer observations within the legacy 100,000,000-token-per-field evidence domain; unknown/inconsistent amounts remain null. The caller owns tariff provenance; no live price table or invoice verification is embedded.

Attempt operations check only host-supplied verified state; null resource ceilings remain unbounded. The host owns nonce generation, reservation, actual process/network execution, secure files, independent review and acceptance. No private model catalog or authorization policy is included. The native failure classifier reports fixed codes, not provider error text. Actual SSE framing, HTTP requests and credential handling remain host-owned.

## Incremental SSE and usage batches (v0.13.0)

| Operation | Request fields besides op |
|---|---|
| sse_summarize | raw_base64 (SSE fixture), elapsed_seconds (one per decoded event plus final elapsed time) |
| provider_round_usage | usage, stream |
| provider_round_raw_usage | rows (per-round usage records) |
| provider_round_stream | rows |
| provider_round_summary | rows, tariff, ttl, elapsed_ms |
| provider_cost_batch | rows: [{usage,tariff,ttl,elapsed_ms}] |

The fixture CLI uses the ordinary bounded JSON request. Streamed frames are capped at 10,000,000 data bytes; duplicate JSON fields and nonfinite numbers are rejected. Terminal failure is checked before deduplication, and completion requires an object with status completed. For streamed inputs the ABI provides two synchronous entry points:

- evidence_sse_consume(read,clock) returns a JSON envelope with response and summary. The clock callback returns elapsed seconds once per parsed event and once at stream completion.
- evidence_sse_next(read) returns a JSON envelope with one event or null on EOF or [DONE]. The caller retains the same line iterator between calls.

Both read callbacks have the C signature const uint8_t* read(size_t* length). Each non-null byte span must remain readable until the next callback or native function return. Null/zero denotes EOF; null/nonzero denotes host read failure. Clock has signature double clock(void), returns finite elapsed seconds; a nonfinite result is an error. Callbacks execute on the calling thread, not background threads. The caller retains the callbacks for the call and frees the returned JSON once with evidence_free. Stream input is incremental and not subject to the JSON request byte ceiling; memory still depends on the largest event, final response, and sequence tracking. There is no raw-delta history in the summary. Unknown event types are counted by name; raw event contents are not a receipt or an independent acceptance signal.

Round usage preserves nonnegative integer observations including counts above the cost-evidence domain; missing or invalid observations remain null. The aggregate includes raw usage, stream event counts, fixed-point estimates and weighted cache observations using the same existing cost contracts. Costs consume caller-supplied tariff strings; use ttl="mixed" for an unknown TTL. No provider transport or tariff lookup is included. Batch results retain input order. Invalid negative event counts are treated as unknown. These operations do not invoke models or grant authority.

## Compatibility and boundaries

- The v1 SQLite schema, source offsets, chunk IDs, source hashes and evidence semantics are retained. The native index can read existing v1 indexes, and previous readers can read newly built v1 indexes within the verified migration cases. Explicit v2 indexes require a v2-aware reader.
- Rust consumers use the library directly or C ABI v1. Host orchestration remains outside the public kernel.
- Retrieval checks original source SHA and literal byte spans. A query reuses verified source bytes only within that query. Root and link checks are cooperative local file safeguards, not an adversarial OS sandbox or proof of independent acceptance.
- Do not load an untrusted native library, index or rubric; apply host path authorization and data retention. Dependency sources retain their respective licenses; `Cargo.lock` pins the build. The native suites have passed on Windows x64, Linux and macOS ARM64; see [full baseline](../../docs/native-v0220-dispatch-verification.md), [subsequent bounded-dispatch verification](../../docs/native-v0220-blocked-verification.md), and [compact graph and retrieval measurements](../../docs/native-v0220-compact-verification.md), [read-snapshot search measurements](../../docs/native-v0220-read-snapshot-verification.md), and [guard and contention measurements](../../docs/native-v0220-rag-guard-verification.md), [bounded guard and scale measurements](../../docs/native-v0220-rag-scale-verification.md), [FTS and rebuild experiments](../../docs/native-v0220-fts-ballistic-verification.md), [native hotpaths and v2 prototypes](../../docs/native-v0220-native-hotpaths-verification.md), [explicit v2 implementation and compatibility](../../docs/native-v0220-rag-v2-verification.md).

Use `paired_compare` (JSON), `paired::compare` (Rust), or `compare --suite FILE --suite-sha256 HEX` (CLI) with a trusted manifest pin. The paired fixture is synthetic; complete pairs, unknown usage and report/output disagreements retain their existing meaning. Index rebuilding refuses unrelated files and uses no-clobber publication for new destinations.

See [Evidence migration](../../docs/evidence-rust-migration.md) and [paired migration](../../docs/paired-rust-migration.md).

## Optional network transport

The v0.14.0 HTTP/SSE library lives in a separate crate, [native/transport](../transport/README.md). This evidence crate remains offline, with its v0.13.0 native manifest and lock unchanged. The network-enabled library reuses its SSE parser.

## Delegation and verification-phase guards (v0.17.0)

dependency_partition accepts tasks (map of task IDs to dependency ID arrays) and returns internal/external arrays per task, preserving dependency order. The caller retains original task records and verifies every external dependency before admitting delegated work.

verification_schedule accepts tasks (ordered list of id, depends_on and optional verification_phase). Allowed phases are functional, integration, real_usage and secondary. Immediate tasks cannot depend on deferred real_usage/secondary tasks. Deferred tasks remain separate acceptance work, not implicit PASS. The caller owns complete graph validation, actual enablement and final independent acceptance.

## Dispatch, adaptive routing and worker observation (v0.18.0)

| Operation | Request fields besides op |
|---|---|
| dispatch_priority | tasks: task ID map with depends_on arrays |
| dispatch_occupancy | rows: ordered task/status/queue_status/owner facts; actors: ordered slot names |
| adaptive_route | mode (count or cause), current, attempts, models, legacy, review, max_attempts, blocked (count) or failure_mode, same_evidence, effort (cause) |
| worker_log_diagnose | raw_base64 (ordinary bounded JSON request) |
| worker_exit_status | workspace_valid, tool_errors, exit_code |

Priority validates the DAG once, retains contiguous integer-indexed dependency and reverse-edge arrays with one range per vertex and the topological order, and sorts by decreasing exact distinct descendant count, then task ID. Total reachability orders and unique-predecessor or unique-successor graphs retain their fast paths. General DAGs are separated into weakly connected components; isolated vertices have zero descendants. Small components use dense bitsets. Larger components first attempt exact single-child and contiguous-suffix reuse, with a traversal budget of eight times the component vertex-plus-edge count. If that attempt exceeds its budget, dense bitsets are used when they fit; otherwise disjoint blocks of at most 4096 target bits per row are accumulated. The bitset matrix is limited to 32 MiB (not a total process memory limit). Components run sequentially and the matrix is reused between blocks. Topological coordinates skip source rows, child edges and word prefixes that cannot reach targets within the active block. If even one word per vertex cannot fit, the direct Rust interface retains the exact linear-space sparse fallback. This is a priority projection, not a promise of runtime completion or worker admission. Occupancy excludes known active slots, then reserves one available slot per unknown running owner. The host retains its additional capacity limits, verified dependencies, resource conflicts, Ballistic gates, actual dispatch and single writer.

Adaptive routing uses the host-supplied ordered unique models, historical legacy alias, review model, attempt counter and cause facts. It returns hold, repeat, increase_effort, upgrade or escalate_to_director with the same host policy meanings. A new route is not a provider call, a valid receipt, or authorization. The actual model catalog, verified receipt and manager grade stay in the host.

The ABI evidence_worker_log(input,len) accepts a borrowed readable raw log byte span, valid until synchronous return. It returns the same JSON envelope as evidence_run; release once with evidence_free. Unlike the ordinary JSON request size limit, this span does not impose an additional log size ceiling. Host-owned path/identity checks and configured resource limits apply first. The implementation reads best-effort JSONL, counts actual error events and known completed-turn skill omissions, aggregates observed token counters, and hashes the exact original bytes. Unknown/invalid usage remains unverified and no raw log content is returned. Worker exit classification produces only pending-review outcomes. No process launch, stop, tree kill, authority or acceptance is granted by these operations.

## Named native commands (v0.22.0)

Run `boiled-evidence --help` for RAG, QA, artifact, compare and fixture commands. Named commands return JSON values; JSON stdin retains the original envelope. Rust hosts can call store and retrieval directly with explicit roots, bounded candidate limits and custom ranked assembly. No interpreter package is distributed.

```sh
boiled-evidence qa counts --report report.xml --format junit
boiled-evidence qa report --report report.xml --sha256 TRUSTED_SHA256 --format junit --case case --required a --required b
boiled-evidence qa declarative --workspace worker --rubric rubric.json --sha256 TRUSTED_SHA256 --case case --required ac
boiled-evidence artifact --run local-run --relative result.bin
boiled-evidence artifact --run local-run --relative result.bin --sha256 TRUSTED_SHA256 --out export.bin
boiled-evidence json validate --file input.json --sha256 TRUSTED_SHA256
boiled-evidence json canonical --file input.json --out canonical.json
```

Both QA report formats, `junit` and `trx`, use the same bounded native parser. Repeat `--required` for every exact expected test or acceptance ID. Counts do not establish provenance, and exit 0 only means the operation completed: inspect `failed` for the pinned QA commands. The rubric must be outside the worker workspace.

Artifact export reads the same guarded snapshot used for its SHA-256 receipt. If supplied, the trusted SHA-256 must match before output creation. The optional output is an exclusive new file containing exact original bytes, not Base64; existing files are never overwritten. Omitting the output returns only the receipt. The caller authorizes both input and destination paths; a successful receipt does not independently establish acceptance.

The JSON commands read a bounded owned file (up to 10,000,000 bytes), optionally compare the original SHA-256 against a trusted pin, and use the existing strict parser. Validate requires an object and returns only its receipt. Canonical accepts any supported JSON value and returns the source hash and canonical-byte receipt; `--out` exclusively creates a new file with the exact canonical bytes, without an added newline or Base64. Duplicate keys, malformed data and nonfinite numbers fail before output creation.

RAG accepts repeated `--alias TERM` and `--ignore-term TERM` search options. Explicitly authorized `.rs` references in a `rag_build` entry are indexed as script evidence, not executed. The named build command uses the same single-read native snapshot as the store; roots and prepared SQL statements are reused for the rebuild. A supplied manifest pin remains mandatory to match when present.

The original ag build remains v1. To opt in, use ag build-v2 --db index-v2.sqlite3 --root skills --source skills/example/SKILL.md (or ag_build_v2 JSON). Both formats support search, info and verify. Cross-format overwrite is refused; build a separate file from guarded sources, verify and switch the caller path explicitly. V2 uses external-content FTS with canonical integer rowids and explicit (BM25 score, rowid) ordering. Read the [v2 compatibility and trust contract](../../docs/native-v0220-rag-v2-verification.md).

Rust hosts may opt into bounded process-local reuse with store::RebuildCache::new(max_entries, max_payload_bytes) and store::rebuild_v2_cached. Every source is freshly guarded and the index is fully reconstructed and published, even on cache hits. This is not persisted or in-place SQL delta maintenance; the payload budget is not a whole-process memory cap. See [cache and native memory measurements](../../docs/native-v0220-rebuild-cache-verification.md).

Internal parsing and SQLite ingestion now share typed documents/chunks/facets and reuse prepared statements for each transaction. The public JSON and v1/v2 schema contracts remain unchanged. SSE summary projection validates ignored JSON subtrees; complete event retrieval still returns full events. See [typed-ingest and SSE verification](../../docs/native-v0220-typed-ingest-verification.md).

Lexical ranking reuses a request-local exact match plan; canonical JSON avoids redundant sorting and ordinary integer string allocation. See [query and canonical writer verification](../../docs/native-v0220-query-canonical-verification.md).

Native ranking retains typed SQL rows until context assembly; canonical journal digests use bounded streaming serialization. See [retrieval boundary and digest measurements](../../docs/native-v0220-retrieval-boundary-verification.md).

Rust hosts with append-only main-source manifests may opt into VerifiedPrefixIndex::new(max_index_bytes) and append_and_publish. The private temporary index revalidates all previous sources, appends only new rows, checks integrity and publishes a full backup. Changed/reordered/deleted prefixes or attachments require a fresh build. See [verified prefix contracts](../../docs/native-v0220-prefix-aggregate-verification.md).

Rust hosts may explicitly use replace_suffix_and_publish for changed or reordered main-source manifests. Checkpoint export and restore_pinned require a separately trusted receipt digest and exact producer pin; restore verifies current sources and authenticated database bytes. Attachments require a fresh rebuild. See [mutable index, recovery and allocation diagnostics](../../docs/native-v0220-mutable-checkpoint-callsites-verification.md).

Rust hosts can opt into replace_manifest_and_publish for complete, valid main-source/attachment groups, storage page accounting and compact_and_publish. The grouped checkpoint receipt uses v2, while main-only checkpoints retain v1. Unsupported or skipped attachments require a fresh rebuild. All reuse requires fresh guarded file verification and the existing pinned-checkpoint trust contract. See [projection, group and compaction verification](../../docs/native-v0220-fixed-projection-groups-verification.md).
