# Scoped native HTTP streaming (v0.15.0)

The optional transport library extends the existing fused Responses SSE path with fixed-route response handles, caller-owned bounded reads and explicit close. Private Batch, probe/smoke and Astra/Solo hosts use the new ABI while retaining their request preparation, existing cost and authority boundaries, file size limits, and recovery policies. No credentials, private role catalog or real responses are included. There is no general network routing or automatic retry.

## Verified behavior (Windows x64)

- Rust transport unit tests: 2 passed (route allowlist and header rejection); release build passed.
- Public Python suite: 140 passed, including seven new real loopback streaming tests.
- Private route/transport regression: 38 passed, including four host-to-native local integrations.
- Private Batch lifecycle and policy regression: 85 passed.
- Private managed Responses, usage and cost guard regression: 90 passed.
- Exact multipart bytes, 2 MiB binary download via 64 KiB reads, request and response metadata, independent handles, premature stream interruption, no redirects and rejected routes were exercised using loopback fixtures.
- The Astra local integration observes the response ID before the stream disconnects and recovers by one GET. This validates the transport/recovery seam, not the external canonical-catalog-driven full Astra workflow (the sibling catalog remains unavailable in the isolated checkout).
- Production HTTP entry points were blocked in the selected private regression harness, except explicit synthetic fixture overrides. No real provider call, model call or invoice verification was performed.

## Scope and limitations

The transport dependency versions are unchanged; only the transport package version advances. Evidence and Ballistic crates and locks are unchanged. The raw interface returns untrusted HTTP body data to the host; existing bounded error parsing and file guards remain host responsibilities. Required proxies and custom CA overrides are blocked rather than bypassed. Live service connectivity, non-Windows execution and cross-platform interoperability were not verified. No new performance benchmark or peak memory measurement was performed. The prior fused HTTP/SSE timing remains historical. Token-count, online authentication, invoice verification and separate diagnostic HTTP paths still use their existing host implementations. The full orchestrator and compatibility-layer removal remain unfinished.
