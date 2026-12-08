# Native authority transport and schedule guards (v0.17.0)

The existing optional transport crate now exposes separate read-only admin Costs/project and AuthServer validation entry points. It rejects unsupported routes and queries, disallows redirects and ambient proxies, and requires a host-pinned AuthServer URL. HTTP is limited to explicitly allowed loopback with an explicit port. The normal provider route does not accept either authority endpoint.

The private host retains real session, project and tenant matching, credential sourcing, exact Decimal aggregate arithmetic, bounded response validation and recovery. No customer credit mutation or per-call invoice inference is introduced. Native dependency partitioning and verification-phase scheduling replace corresponding pure host calculations; actual delegation admission, evidence, writer transaction and execution remain host-owned.

## Verification (Windows x64)

- Evidence crate: 50 native tests; transport crate: 4 native tests.
- Existing Python delegation partition and verification schedule: 200 generated valid-graph cases each matched the previous implementation, including rejection of immediate-to-deferred dependencies.
- Actual loopback transport tests cover admin read-only route, exact response bytes, separate credentials and route namespaces, URL pin, no-store, redirects and invalid query rejection. Private loopback AuthServer tests exercise session revocation, identity mismatch, strict authority pin, proxy behavior and malformed/oversized responses. Admin fixtures verify exact read-only project/cost flow; no live admin credentials.
- Public Python regression: 147 passed. Targeted private authority/invoice: 57 passed; cost and authority policy: 89 passed; managed admission/schedule and orchestration: 74 passed. No actual provider, customer, or production AuthServer request was made.

The initial test harness refused a localhost default-port candidate before the expected domain error. Synthetic HTTP now explicitly requires a port in both the native and host gates. This is an intentional tightening; production HTTPS behavior is unchanged within the validated route domain.

Existing dependency versions are unchanged. No cross-platform, positive live TLS, invoice accuracy, performance or peak-memory claim is made. Full orchestrator replacement and Python compatibility removal remain unfinished.
