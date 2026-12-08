# Optional native HTTP/SSE transport (v0.17.0)

Build the optional native library separately. The evidence and Ballistic crates remain offline at runtime; generated property tests use separately locked dev-dependencies.

~~~sh
cargo build --release --locked --manifest-path native/transport/Cargo.toml
~~~

This library is network-capable. It does not approve, reserve or settle any cost or decide whether to invoke a provider. The host must do so before calling it. Its fused SSE entry point performs one POST to the fixed HTTPS URL https://api.openai.com/v1/responses and streams the response directly through the existing SSE parser. The caller supplies exact UTF-8 JSON body bytes and its already-authorized credential. The public API never chooses a model, creates prompts or reads a credential store.

## C ABI v1

- transport_abi_version() returns 1.
- transport_post(body,body_len,key,key_len,timeout_ms) is synchronous. Body/key are borrowed readable byte spans. Key must be nonempty printable ASCII without spaces. timeout_ms is an unsigned integer; 0 means no explicit deadline. The host must keep both spans alive until return.
- transport_fixture(body,body_len,port,timeout_ms) sends only to literal HTTP 127.0.0.1 on a nonzero port with the fixed dummy credential local-fixture-only. transport_fixture_tls is the corresponding local HTTPS probe with normal public CA verification. Neither accepts a caller credential or arbitrary address.
- Each request returns a NUL-terminated JSON envelope {ok,result} or {ok,error}; a successful result contains response and summary. Free once using transport_free from the same library. Never log response contents or credentials.

TLS uses rustls and the pinned WebPKI public roots; certificate verification is not disabled. Automatic redirects and application-level retries are disabled. The library creates a fresh HTTP agent per call (no pooled retry). Only an explicit unambiguous HTTP 400 reasoning-effort rejection gets the special unsupported-effort code. The fused SSE error envelope does not return response error messages, bodies or credential bytes. SSE enforces a 10,000,000-byte data-frame limit and a corresponding bounded physical line, rejects duplicate JSON fields and invalid or repeated completion, and cannot hide terminal failures by sequence deduplication. Only fixed error categories and operational metadata leave the summary. The final response requires host-side validation. A connection failure can mean an uncertain remote outcome; do not infer that no charge occurred or retry automatically.

The direct transport explicitly does not use proxies. Hosts must reject unsupported proxy or custom trust requirements rather than silently weaken authorization. Other OS trust stores, proxy/TLS interception and live service connectivity are not validated by this release. A positive timeout bounds the network operation; a host deadline is checked before and after the call. This is not a distributed exactly-once guarantee.

## Local tests

Run cargo test --locked --manifest-path native/transport/Cargo.toml. Native loopback fixtures use Rust TCP and Rustls; ephemeral TLS certificates require OpenSSL CLI. No real keys or provider calls. See [migration evidence](../../docs/http-rust-migration.md) for loopback comparisons and the separate self-signed TLS rejection experiment. HTTP dependencies are pinned by this crate's Cargo.lock.

## Scoped streaming ABI (v0.15.0)

The additive raw HTTP interface supports approved requests whose response must be consumed incrementally by the host. It reuses the same direct TLS/no-redirect agent configuration. Production origin is fixed to https://api.openai.com. The allowed routes are:

| Method | Path |
|---|---|
| POST | /v1/responses, /v1/responses/input_tokens, /v1/files, /v1/batches |
| POST | /v1/batches/batch_ID/cancel |
| GET | /v1/batches?limit=1, /v1/batches/batch_ID |
| GET | /v1/files/file-ID/content (file_ prefix also accepted) |
| GET | /v1/responses/resp_ID, /v1/responses/resp_ID/input_items?order=desc&limit=1 |

The metadata JSON contains method, path, optional content_type, accept and client_id. Content type is application/json for JSON POSTs; file upload requires the existing multipart/form-data boundary format agentflow plus 32 hexadecimal characters. GET has no body. Accept is application/json or text/event-stream. Client request ID, if present, is af- plus 32 hexadecimal characters. IDs are ASCII and bounded. Paths are not arbitrary URLs; percent-encoded or extra path/query fragments are rejected.

- transport_open(meta,meta_len,body,body_len,key,key_len,timeout_ms) opens one response. transport_open_fixture(meta,meta_len,body,body_len,port,timeout_ms) uses literal loopback and the dummy key. All input spans are borrowed until return.
- The returned JSON envelope contains a process-local numeric handle, status, content_type and request_id. Free it with transport_free. Non-2xx status is returned as metadata, not silently retried; the host can inspect the bounded error body.
- transport_read(handle,buffer,length) writes into a caller-owned writable span of at most 65,536 bytes. Return value is bytes read, zero for EOF or -1 on error. The caller must serialize operations on each handle. Separate handles can be read independently. Never use a closed handle.
- transport_close(handle) releases the registered reader (idempotent on an already removed handle). Always close on success, failure or early exit. No implicit resend occurs after a read failure.

Native Rust StreamingResponse owns its body and implements std::io::Read with bounded chunks. The host retains its existing Batch download limits and exclusive writes, Astra stream/line limits, client request IDs and preterminal response-ID observations, and GET-only recovery. The raw interface deliberately exposes untrusted body bytes to the host rather than enforcing model semantics. It has no general URL, proxy or custom-CA support and does not grant authorization. See [v0.15.0 evidence](../../docs/http-stream-rust-migration.md).

## Additional scoped adapters (v0.16.0)

The input-token counter and auxiliary contract, review, generation and diagnostic Responses adapters now use the same fixed-origin native HTTP reader. The input-token endpoint is diagnostic only and does not verify a paid invoice. Admin Costs and external AuthServer URLs are not allowed by this library. Host-level authorization and request policy remain mandatory. See [validation](../../docs/remaining-http-rust-migration.md).

## Separate read-only authority ABI (v0.17.0)

These are distinct from the ordinary Responses streaming API; its allowlist still excludes admin and AuthServer routes. The host must authorize and supply the correct credential. The library does not validate JWT signatures, determine membership, verify invoices, or grant permissions.

- transport_admin_open(path,path_len,key,key_len,timeout_ms): fixed HTTPS OpenAI origin, GET only; path is /v1/organization/costs (with optional allowlisted query fields) or /v1/organization/projects/proj_ID. Query keys are start_time, end_time, bucket_width=1d, limit, group_by%5B%5D=project_id, project_ids%5B%5D, and page. Duplicate/unknown keys and malformed cursor escapes are rejected. The host continues to enforce the actual range, project and pagination policies.
- transport_admin_fixture(path,path_len,port,timeout_ms): same admin routes on literal loopback with a dummy credential only.
- transport_auth_open(url,url_len,pin,pin_len,key,key_len,timeout_ms,allow_http): GET only, exact /v1/auth/session/validate path without query, fragment or userinfo. The host supplies the trusted configured pin, not a value derived from an untrusted request. HTTPS is verified with public roots. Explicitly enabled synthetic loopback HTTP requires a nonzero explicit port; localhost is mapped to literal 127.0.0.1, not resolved through ambient DNS. In strict managed use the host also requires its synthetic-only flag.
- transport_auth_tls_fixture(url,url_len,pin,pin_len,key,key_len,ca,ca_len,timeout_ms): test-only HTTPS authority route. Requires an exact pin, literal 127.0.0.1, nonzero explicit port, and DER test CA of 1..16384 bytes. The CA is scoped to this request; certificate and hostname checks remain enabled. Use synthetic credentials only. No production trust-store or ordinary transport changes.
- All four use the existing process-local response reader and close ABI. Positive timeout (up to 30 seconds) is mandatory. Status/content-type/body are untrusted; the host retains the 4 KiB AuthServer and 1 MiB admin response budgets and closes handles on failure.

Both read-only transport paths ignore ambient proxies and forbid redirects. AuthServer requests include Cache-Control: no-store. The host blocks explicit unverified CA overrides. Credentials stay borrowed for the native call and are not returned in errors. TLS trust-store changes and live service access are not verified here. The native transfer is not a proof that the remote service authorized a session or that a cost report is an invoice.

## Native Rust API (v0.22.0)

open_response, fixture_response, admin_response and auth_response return owned StreamingResponse values. read_chunk reads into caller buffers up to 65536 bytes. Dropping the response closes the body. The existing C ABI uses the same implementation and explicit close semantics.
