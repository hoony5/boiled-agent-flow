# Security boundaries

This release is a local, offline library. It does not launch agents or external programs, authorize tools, or install hooks. The host is responsible for authentication, execution isolation, permissions, atomic queue transitions and acceptance.

- Use only caller-approved evidence and source roots. Do not place secrets, credentials, private run logs or a production data dump in examples or an index committed to Git.
- The path/receipt helpers and QA readers are intended for cooperative local workspaces. They are not a hardened sandbox against a concurrent adversarial writer. Isolate untrusted workers at the OS/container boundary.
- SHA-256 receipts detect changes relative to a trusted pinned digest. They are not signatures, proof of authorship, or proof of execution.
- Keep frozen inputs, rubric and expected acceptance IDs outside the worker's writable workspace. An operator report is not independently authenticated. Do not classify an incomplete or skipped test as a pass.
- A fencing nonce identifies an assignment, not an authenticated actor. The host must atomically publish and check the current claim. No distributed lease or process-liveness guarantees are provided here.
- Derived SQLite FTS data contains searchable document text. Treat the index as sensitive as the source and apply the host's retention and deletion rules.

- The native evidence CLI and ABI inherit the caller process permissions. Explicit approved source roots, a separate derived index destination, trusted source/report hashes, and authorized input paths remain mandatory host responsibilities. Native path and file-identity checks are cooperative safeguards, not a sandbox. Never load untrusted libraries, indexes or rubrics. Verified source bytes are cached only within each retrieval query.

- Evidence index rebuild only replaces an existing recognized v1 index; a new destination is published without clobbering an existing file. A corrupt or unrelated destination requires explicit operator recovery at a different path. The caller must still serialize concurrent rebuilds and enforce path authorization.
- Paired comparison consumes a SHA-pinned suite, not live execution. Synthetic fixture creation requires a new directory. Artifact receipts reject hardlinks, links, path traversal and oversized files; these are cooperative local safeguards, not an adversarial sandbox.

- The runtime contract operations consume host-asserted facts; they do not grant permissions, authenticate actors, acquire worker locks or accept a product. Fencing nonces are ownership identifiers, not credentials. Journal digests attest consistency with pinned bytes, not authorship. The caller must authorize every actual state mutation and retain its single-writer protocol.

- v0.10.0 adds real OS writer-lock handles for cooperating processes and native storage operations. Mutating storage requests require caller-approved paths and the existing single-writer transaction. A file identity stamp is not an authorization token. A lock handle is valid only in its originating ABI process and must be released exactly once. File checks do not isolate an adversarial writer; power-loss and distributed storage semantics are not established. Failed pending publication preserves the pending file for explicit recovery.

- v0.11.0 verified segment replay rejects duplicate keys, nonfinite numbers, malformed UTF-8/JSON, unsupported nesting and invalid hash links. The caller still owns trusted digests and the writer protocol. Provider guard results are local policy checks over host-supplied facts, not credentials, billing verification or execution authorization.

- v0.12.0 result and attempt guards are pure checks over host-supplied facts. They do not authorize requests, authenticate model identities, execute tools, write stage files or accept work. The host must validate actual input/argument data and maintain its existing single-writer reservation and execution protocol. Failure-log classification returns only stable codes; it refuses linked, oversized or otherwise unsafe owned logs. Rate estimates are not invoices.

- v0.13.0 SSE callbacks are synchronous on the calling thread; callers retain borrowed line memory until the next callback or function return and propagate host errors. No network or credentials are used by the native parser. Only operational counts, byte lengths and timings belong in the summary; final responses remain untrusted host-validation inputs. Cost and round receipts are estimates/observations, not authorization or invoicing.

- The optional v0.14.0 transport is network-capable and must be invoked only after host authorization and cost reservation. Production destination is fixed to the HTTPS Responses endpoint, with public root TLS verification and no redirects or application-level retry. Fixture destinations are literal loopback with a dummy credential. The managed host rejects required proxies and explicit custom CA overrides. Credentials and request bytes are not written to files or included in returned errors by this module. Actual provider responses remain untrusted; there is no acceptance authority in the transport. See native/transport/README.md.

- v0.15.0 raw streaming HTTP is restricted to the fixed API origin and an exact method/path/header allowlist. Production requests are explicit caller-authorized operations; fixture requests are literal loopback and dummy-key only. Raw response bodies, including error bodies, are untrusted data available to the host; the host retains its size limits and redaction policy. Close response handles on success and failure. These are local transport contracts, not authentication, billing or exactly-once execution guarantees.

- v0.16.0 adds only the fixed Responses input-token counter route; it does not authorize invoice or account decisions. Administrative Costs and external AuthServer URLs remain outside the native transport allowlist. Auxiliary host requests still require explicit approval and cost policy; no fallback to Python network transport is introduced.

- v0.17.0 separates read-only admin and AuthServer transport from ordinary provider routes. A trusted host must supply the correct bearer and authority URL pin. No redirects, proxy inheritance, generic URL routing, identity authority, invoice settlement or customer credit mutation are introduced. Synthetic loopback HTTP requires explicit opt-in and port. Exact admin aggregate arithmetic and remote membership validation remain outside the Rust transport.
