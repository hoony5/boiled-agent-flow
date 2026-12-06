# Additional fixed-origin Responses HTTP migration (v0.16.0)

## Scope

The native transport allowlist now admits POST /v1/responses/input_tokens. The private host reuses the v0.15.0 Rust streaming HTTP reader for input counting, contract generation, build generation, review, shared-memory acknowledgment and five-layer natural review. The request payload, approval, cost reservation, validation and domain logic remain in the original host modules. No arbitrary URL support, automatic retry or real model call was added.

The organization Costs audit and external AuthServer online verification were intentionally not migrated. They use separate authority, credential and URL contracts; silently substituting a general Responses client would be incorrect.

## Verification

The release build and Rust allowlist tests run offline. Public Python ABI and local HTTP fixtures cover the count endpoint and existing fixed routes. Private unit suites verify input-count bounds, response review, shared memory, Batch and managed request behavior, with live production HTTP explicitly blocked by the test harness. A local fixture checks the host input-count adapter reaches the native route and receives its original JSON response.

The migration does not prove live connectivity, pricing, authentication or invoice accuracy. Windows x64 only; no new dependency crates or performance claim. See the test logs from the build for exact pass counts.
