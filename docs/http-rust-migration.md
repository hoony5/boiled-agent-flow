# Native HTTP/SSE transport (v0.14.0)

The optional network crate integrates the existing Rust SSE parser with a synchronous fixed-origin HTTPS transport, rather than passing every response line back through Python callbacks. The offline core manifest/lock is unchanged. The private managed host retains its existing cost reservation, authorization, credential source, journal, artifact and review boundaries. Other provider transports remain Python.

## Verified scope (Windows x64)

- Real local HTTP tests: request body and dummy authorization, SSE summary, no redirect, disconnect/no resend, HTTP errors, explicit reasoning rejection, ambiguous error rejection, timeout, content type and truncated frames. Public suite: 133 tests passed, including nine new loopback/ABI tests.
- Three loopback HTTP/SSE equivalence fixtures (1, 10 and 2,400 pre-terminal events) matched the previous HTTP plus SSE callback path in response and all non-clock summary fields, and exact request bytes matched.
- Separate local TLS experiment: a freshly generated self-signed certificate was rejected before any HTTP bytes were received. No certificate was installed or persisted.
- Private managed transport and response regression: 83 tests passed. Authority/cost regression covers 92 executed tests. The external Astra catalog integration setup was blocked in the isolated checkout because its sibling canonical source was absent. The required file was not in the local sibling repository's committed HEAD; no dirty external source was copied. Do not treat that suite as passed.
- No actual provider requests or charges. Private tests block the production native POST by default and use synthetic mocks at the explicit seam.

## Local timing

Two warmups and seven alternating samples with a real loopback HTTP server and the same 2,400 generated pre-terminal SSE events. Previous host (Python HTTP plus Rust callbacks) median 94.1945 ms; native HTTP/SSE median 7.4656 ms; 12.617x local median improvement. These measurements occurred on a shared Windows host and are not a controlled network/provider performance benchmark. Raw samples: [measurement](http-rust-measurement.json).

The separate transport lock contains 86 packages including the existing evidence dependency and 29 additional external package/version identities relative to the offline evidence lock. Built transport DLL: 6,685,184 bytes. The offline lock is unchanged. Peak memory, positive live HTTPS service access, other OSes, proxy and custom CA compatibility are not measured. Required proxy/custom CA settings fail closed in the managed host. There is no live billing or independent product acceptance evidence.
