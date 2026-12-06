# Optional native Responses HTTP/SSE transport (v0.14.0)

Build the optional native library separately. The evidence and Ballistic crates remain offline and retain their existing dependencies and locks.

~~~sh
cargo build --release --locked --manifest-path native/transport/Cargo.toml
~~~

This library is network-capable. It does not approve, reserve or settle any cost or decide whether to invoke a provider. The host must do so before calling it. It performs one POST to the fixed HTTPS URL https://api.openai.com/v1/responses and streams the response directly through the existing SSE parser. The caller supplies exact UTF-8 JSON body bytes and its already-authorized credential. The public API never chooses a model, creates prompts or reads a credential store.

## C ABI v1

- transport_abi_version() returns 1.
- transport_post(body,body_len,key,key_len,timeout_ms) is synchronous. Body/key are borrowed readable byte spans. Key must be nonempty printable ASCII without spaces. timeout_ms is an unsigned integer; 0 means no explicit deadline. The host must keep both spans alive until return.
- transport_fixture(body,body_len,port,timeout_ms) sends only to literal HTTP 127.0.0.1 on a nonzero port with the fixed dummy credential local-fixture-only. transport_fixture_tls is the corresponding local HTTPS probe with normal public CA verification. Neither accepts a caller credential or arbitrary address.
- Each request returns a NUL-terminated JSON envelope {ok,result} or {ok,error}; a successful result contains response and summary. Free once using transport_free from the same library. Never log response contents or credentials.

TLS uses rustls and the pinned WebPKI public roots; certificate verification is not disabled. Automatic redirects and application-level retries are disabled. The library creates a fresh HTTP agent per call (no pooled retry). Only an explicit unambiguous HTTP 400 reasoning-effort rejection gets the special unsupported-effort code. Errors do not return response error messages, bodies or credential bytes. SSE parsing still validates terminal completion and only emits operational metadata in the summary. The final response requires host-side validation. A connection failure can mean an uncertain remote outcome; do not infer that no charge occurred or retry automatically.

The direct transport explicitly does not use proxies. The integrated Python host checks OS/environment HTTPS proxy settings and custom SSL_CERT_FILE/SSL_CERT_DIR overrides, and fails closed when these require unverified behavior. Other OS trust stores, proxy/TLS interception and live service connectivity are not validated by this release. A positive timeout bounds the network operation; a host deadline is checked before and after the call. This is not a distributed exactly-once guarantee.

## Local tests

After building the three crates, run the Python regression suite from the checkout. The transport tests use a local ThreadingHTTPServer and no real keys. See [migration evidence](../../docs/http-rust-migration.md) for loopback comparisons and the separate self-signed TLS rejection experiment. New HTTP dependencies are pinned by this crate's Cargo.lock. The offline evidence lock is unchanged.
