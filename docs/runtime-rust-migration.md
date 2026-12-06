# Runtime Rust migration (v0.8.0)

## Scope

Native dependency validation, cooperative fencing, SHA-linked journal verification/folding and seven basic task lifecycle transitions replace the corresponding Python computation. The private host retains canonical JSON serialization, UUID generation, policy/admission, file locks, durable append and rotation, state reconciliation, observation callbacks, submission and approval. No execution authority is granted by the native operations.

The original canonical UTF-8 event/ticket bytes are passed to Rust instead of regenerating old hashes in another serialization format. JSON numbers preserve arbitrary-precision integer values. The journal's raw-batch ABI borrows the canonical JSON event payload, avoiding extra string escaping. The CLI retains the explicit canonical-string operation. Both use the same verification/fold logic. Batches contain up to 128 records and 8 MB of canonical bytes.

## Verification

- 160 generated DAG validity comparisons against the prior public Python validator.
- 576 cooperative fencing checks against the prior implementation, including Unicode/float payloads, generation, projection and actor checks.
- 1,176 lifecycle combinations against the prior host handlers; returned results/errors and mutated row fields match.
- 1,200 actual fixture journal events across three segments; final snapshot, sequence and digest match the old reader and independent generated expectation, with observer order preserved.
- Native evidence contract tests: 19 passed. Added deep 5,000-node DAG, stale assignment, legacy snapshot/delta and large integer, malformed prefix and borrowed raw batch tests.
- Public regression: 117 passed. Private targeted core, relay and journal regression: 150 tests (109 + 34 + 7) passed in the initial integration. Final release reruns are checked before publication.

These are local fixture comparisons, not real agent performance, authentication proofs or independent product QA. The private baseline is not part of the public release. The native contract tests are included in this repository.

## Journal timing

Windows x64, 1,200-event fixture, two warmups and five samples per implementation, including host canonicalization, disk I/O, native fold and ABI transport. Final median: previous Python 44.6945 ms; Rust through the host 48.6435 ms; latency change **+8.84%** (slower). The initial escaped-JSON transport was also slower; raw-value batching reduces the extra encoding work but does not establish a speedup. Sequential local measurements are not a controlled benchmark across all workloads.

Raw samples: [runtime-rust-measurement.json](runtime-rust-measurement.json). No provider or model calls. Memory and non-Windows execution were not measured.

## Remaining work

Host durable journal I/O, locking, canonical serialization, policy and orchestration are not migrated by this release. Native validation is not authentication, process isolation, or an independently accepted task.
