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

## Compatibility and boundaries

- The v1 SQLite schema, source offsets, chunk IDs, source hashes and evidence semantics are retained. The native index can read the existing v1 index, and the previous reader can read the native index, within the verified migration cases.
- Python compatibility APIs use ABI v1 through `ctypes`, loading a locally built library or an explicitly configured absolute `BOILED_EVIDENCE_LIBRARY` path. Missing or incompatible binaries fail rather than selecting the old computation. Legacy host-specific SQL/callbacks and orchestration still use Python.
- Retrieval checks original source SHA and literal byte spans. A query reuses verified source bytes only within that query. Root and link checks are cooperative local file safeguards, not an adversarial OS sandbox or proof of independent acceptance.
- Do not load an untrusted native library, index or rubric; apply host path authorization and data retention. Dependency sources retain their respective licenses; `Cargo.lock` pins the build. Windows x64 has been exercised; other platforms are not yet verified.

Use paired_compare with a trusted manifest pin. The paired fixture is synthetic; complete pairs, unknown usage and report/output disagreements retain their existing meaning. The compatibility helper compare_frozen requires a matching pinned suite.json; use compare for arbitrary manifest filenames. Index rebuilding refuses unrelated files and uses no-clobber publication for new destinations.

See [Evidence migration](../../docs/evidence-rust-migration.md) and [paired migration](../../docs/paired-rust-migration.md).
