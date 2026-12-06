# Native JSON and provider policy migration (v0.11.0)

Verified journal replay now reads and folds a complete bounded segment in Rust rather than serializing each parsed host event back across the ABI. Owned JSON validation also uses the native strict parser. General Python object serialization, creation of new event bytes, raw-event iteration, host-specific SQL, authorization, recovery and actual provider transport remain Python responsibilities.

## Compatibility evidence (Windows x64)

- 508,168 finite float values: 500,000 seeded random binary64 bit patterns (finite subset), all powers of two in the finite exponent range, their adjacent values, negatives and explicit boundary cases. Actual native canonical bytes matched Python on every case. The initial Rust default formatting experiment had 40 differences in 202,013 values; nearest-even correction and the legacy exponent convention resolve these observed counterexamples.
- 305 canonical JSON cases: nested objects, Unicode, escaped keys/strings, large integers, negative zero, exponent and underflow forms matched Python bytes and SHA.
- 560 provider resource setting cases, 114 session policy cases, 60 reserved-call cases and 400 cache-usage cases matched the previous host. No actual provider call occurred. No implicit resource ceilings were introduced.
- 1,200 journal fixture records across three segments: state, sequence, digest and ordered observation bytes matched the previous host and generated expectation.
- Native Evidence tests: 35 passed. Public regression: 117 passed. Private targeted regression: 203 passed (34 ownership, 46 journal/backup, 48 provider-policy/relay, 75 host).
- Strict JSON limits and malformed-input rejection are explicit. This is finite differential evidence, not a universal proof of all IEEE-754 values or all legacy malformed documents.

## Local timing

Same 1,200-record fixture, two warmups per implementation, seven alternating-order samples, including host and file I/O. Previous median 76.8177 ms; native segment replay 30.4437 ms; 2.523x local median speedup. Peak memory, other filesystems/OS, real provider performance and complete runtime latency were not measured. See [raw samples](json-policy-rust-measurement.json).

Provider admission and execution still require the host's authenticated, authorized transaction. Cache metrics are observations, not invoices. There is no provider execution or test execution in the native guard.
