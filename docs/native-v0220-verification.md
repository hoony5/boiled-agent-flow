# v0.22.0 — Rust-only public migration

The public distribution removes interpreter code, bindings, package metadata, test runners and examples. v0.21.0 preserves the old source and independent regression baseline. The private host is out of scope.

| Removed surface | Native replacement |
|---|---|
| Ballistic adapters | Rust library, JSON stdin CLI, C ABI |
| RAG console scripts and callbacks | boiled-evidence rag, store and retrieval API with explicit inputs |
| Paired evaluation scripts | boiled-evidence fixture / compare |
| HTTP and authority adapters | owned StreamingResponse and scoped Rust entry points; existing C ABI |
| Process adapters | Rust execute and existing ABI v2 |
| Python tests and examples | Cargo unit/integration/property suites, native TCP/TLS and Job fixtures, Rust workload examples |

Python import compatibility is intentionally broken. Host callbacks, orchestration, authentication policy and actual provider execution remain host responsibilities. No interpreter is required. A platform C toolchain builds bundled native dependencies; OpenSSL CLI generates test-only certificates.

## Verification

Historical Python-based measurements are not rewritten as native performance measurements.

### Windows x64

- Four locked, offline release builds and native Cargo test suites: 115 passed, 0 failed (Ballistic 17, Evidence 74, Process 11, Transport 13). Property cases: 1024.
- Rustfmt check: all four crates passed.
- Ranked CPU workload: 12 training and 8 holdout trials per arm; output oracle passed, model calls 0. Observed median wall time: one worker 160 ms, four workers 42 ms. This is a local fixture, not a general performance claim.
- One-time migration check outside the new source tree: archived v0.21.0 tests against the newly built native DLLs, 169 passed, 1 skipped, 0 failed. This is independent regression evidence, not a retained build/test dependency.
- Source audit: 58 tracked Python files and packaging manifest removed; the redundant SQL schema copy is removed in favor of the Rust schema. No tracked Python source, bytecode or Python packaging manifest remains.
