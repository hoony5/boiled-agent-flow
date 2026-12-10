//! Native fixed-origin Responses transport. The caller owns authentication,
//! budget reservation, authorization and review. No retries or redirects.
use boiled_evidence_core::{
    common::{require, Result},
    sse::{self, LineSource},
};
use serde_json::{json, Value};
mod authority;
mod raw;
pub use authority::{
    admin_fixture_response, admin_response, auth_response, auth_tls_fixture_response,
};
pub use raw::{fixture_response, open_response, StreamingResponse};
use std::{
    ffi::{c_char, CString},
    io::{BufRead, BufReader, Read},
    time::{Duration, Instant},
};

const ORIGIN: &str = "https://api.openai.com/v1/responses";
const NETWORK: &str = "queue_provider_responses_transport_error";
const LIMIT: &str = "queue_provider_responses_runtime_limit";
const MAX_SSE_LINE_BYTES: usize = sse::MAX_FRAME_BYTES + b"data: \r\n".len();
struct Stream<R> {
    reader: BufReader<R>,
    pending: usize,
    line: Vec<u8>,
    deadline: Option<Instant>,
}
impl<R: Read> LineSource for Stream<R> {
    fn line(&mut self) -> Result<Option<&[u8]>> {
        self.reader.consume(std::mem::take(&mut self.pending));
        self.line.clear();
        // Borrow complete lines in the buffered input. The caller's
        // LineSource contract permits the borrow until the next read.
        // A spanning line uses the old bounded assembly path.
        let deadline = self.deadline;
        let map_error = |_| if expired(deadline) { LIMIT } else { NETWORK };
        let complete = loop {
            match self.reader.fill_buf() {
                Ok([]) => {
                    require(!expired(deadline), LIMIT)?;
                    return Ok(None);
                }
                Ok(buf) => break memchr::memchr(b'\n', buf).map(|i| i + 1),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(map_error(e).into()),
            }
        };
        if let Some(n) = complete {
            require(n <= MAX_SSE_LINE_BYTES, "responses_sse_frame_limit")?;
            require(!expired(deadline), LIMIT)?;
            self.pending = n;
            return Ok(Some(&self.reader.buffer()[..n]));
        }
        let first = self.reader.buffer().len().min(MAX_SSE_LINE_BYTES + 1);
        self.line.extend_from_slice(&self.reader.buffer()[..first]);
        self.reader.consume(first);
        require(first <= MAX_SSE_LINE_BYTES, "responses_sse_frame_limit")?;
        let remaining = MAX_SSE_LINE_BYTES + 1 - first;
        let additional = self
            .reader
            .by_ref()
            .take(remaining as u64)
            .read_until(b'\n', &mut self.line)
            .map_err(map_error)?;
        require(
            first + additional <= MAX_SSE_LINE_BYTES,
            "responses_sse_frame_limit",
        )?;
        require(!expired(deadline), LIMIT)?;
        Ok(Some(self.line.as_slice()))
    }
}

fn expired(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|d| Instant::now() >= d)
}
fn deadline(seconds: Option<Duration>) -> Result<Option<Instant>> {
    seconds
        .map(|d| {
            Instant::now()
                .checked_add(d)
                .ok_or_else(|| "invalid_transport_timeout".into())
        })
        .transpose()
}
fn agent(timeout: Option<Duration>, tls: ureq::tls::TlsConfig) -> ureq::Agent {
    let setup = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .max_idle_connections(0)
        .tls_config(tls)
        .timeout_global(timeout)
        .timeout_connect(timeout.map(|d| d.min(Duration::from_secs(30))))
        .build();
    setup.into()
}
fn unsupported(raw: &[u8]) -> bool {
    let Ok(v) = boiled_evidence_core::strict_json::object(raw) else {
        return false;
    };
    let e = &v["error"];
    matches!(
        e["param"].as_str(),
        Some("reasoning.effort" | "reasoning_effort")
    ) && matches!(
        e["code"].as_str(),
        Some("unsupported_value" | "unsupported_parameter")
    )
}
fn http_failure(status: u16, body: &mut impl Read) -> String {
    if status == 400 {
        let mut raw = Vec::new();
        if body.take(65_536).read_to_end(&mut raw).is_ok() && unsupported(&raw) {
            return "queue_provider_responses_reasoning_effort_unsupported".into();
        }
    }
    format!("queue_provider_responses_http_{status}")
}
fn receive<R: Read>(
    status: u16,
    content_type: &str,
    mut body: R,
    deadline: Option<Instant>,
) -> Result<Value> {
    if !(200..300).contains(&status) {
        return Err(http_failure(status, &mut body));
    }
    require(
        content_type
            .to_ascii_lowercase()
            .contains("text/event-stream"),
        "queue_provider_responses_sse_required",
    )?;
    let began = Instant::now();
    let mut stream = Stream {
        reader: BufReader::new(body),
        pending: 0,
        line: Vec::new(),
        deadline,
    };
    let result = sse::consume(&mut stream, || Ok(began.elapsed().as_secs_f64()))?;
    require(!expired(deadline), LIMIT)?;
    Ok(result)
}
fn exchange(
    url: &str,
    key: &str,
    body: &[u8],
    timeout: Option<Duration>,
    tls: ureq::tls::TlsConfig,
) -> Result<Value> {
    require(
        !key.is_empty() && key.bytes().all(|b| (33..=126).contains(&b)),
        "invalid_transport_credential",
    )?;
    let end = deadline(timeout)?;
    let client = agent(timeout, tls);
    let mut authorization = ureq::http::HeaderValue::from_str(&format!("Bearer {key}"))
        .map_err(|_| "invalid_transport_credential")?;
    authorization.set_sensitive(true);
    let response = client
        .post(url)
        .header("Content-Type", "application/json")
        .header("Authorization", authorization)
        .header("Accept", "text/event-stream")
        .send(body)
        .map_err(|_| if expired(end) { LIMIT } else { NETWORK })?;
    let status = response.status().as_u16();
    let content = response
        .headers()
        .get("Content-Type")
        .and_then(|x| x.to_str().ok())
        .unwrap_or("")
        .to_owned();
    receive(status, &content, response.into_body().into_reader(), end)
}
fn timeout(ms: u64) -> Option<Duration> {
    (ms != 0).then(|| Duration::from_millis(ms))
}
/// Only the pinned production endpoint can receive a caller credential.
pub fn post(key: &str, body: &[u8], timeout_ms: u64) -> Result<Value> {
    exchange(
        ORIGIN,
        key,
        body,
        timeout(timeout_ms),
        ureq::tls::TlsConfig::default(),
    )
}
/// Local fixture mode cannot take a caller credential or arbitrary address.
pub fn fixture(port: u16, body: &[u8], timeout_ms: u64) -> Result<Value> {
    require(port != 0, "invalid_fixture_port")?;
    exchange(
        &format!("http://127.0.0.1:{port}/v1/responses"),
        "local-fixture-only",
        body,
        timeout(timeout_ms),
        ureq::tls::TlsConfig::default(),
    )
}
/// A local-only TLS probe uses normal public root verification and a dummy key.
pub fn fixture_tls(port: u16, body: &[u8], timeout_ms: u64) -> Result<Value> {
    require(port != 0, "invalid_fixture_port")?;
    exchange(
        &format!("https://127.0.0.1:{port}/v1/responses"),
        "local-fixture-only",
        body,
        timeout(timeout_ms),
        ureq::tls::TlsConfig::default(),
    )
}
fn reply(result: std::thread::Result<Result<Value>>) -> *mut c_char {
    let envelope = match result {
        Ok(Ok(v)) => json!({"ok":true,"result":v}),
        Ok(Err(e)) => json!({"ok":false,"error":e}),
        Err(_) => json!({"ok":false,"error":"internal_native_error"}),
    };
    CString::new(envelope.to_string())
        .expect("JSON contains no literal NUL")
        .into_raw()
}
#[no_mangle]
pub extern "C" fn transport_abi_version() -> u32 {
    1
}
unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> Result<&'a [u8]> {
    require(
        !ptr.is_null() && len <= isize::MAX as usize,
        "invalid_transport_buffer",
    )?;
    Ok(unsafe { std::slice::from_raw_parts(ptr, len) })
}
/// # Safety
/// Body and credential are borrowed readable spans for this synchronous call.
/// Never log them. Free returned JSON exactly once using transport_free.
#[no_mangle]
pub unsafe extern "C" fn transport_post(
    body: *const u8,
    len: usize,
    key: *const u8,
    key_len: usize,
    timeout_ms: u64,
) -> *mut c_char {
    reply(std::panic::catch_unwind(|| {
        let body = unsafe { bytes(body, len) }?;
        let key = std::str::from_utf8(unsafe { bytes(key, key_len) }?)
            .map_err(|_| "invalid_transport_credential")?;
        post(key, body, timeout_ms)
    }))
}
/// # Safety
/// Body is a readable span. Local-only synthetic transport, no live key.
#[no_mangle]
pub unsafe extern "C" fn transport_fixture(
    body: *const u8,
    len: usize,
    port: u16,
    timeout_ms: u64,
) -> *mut c_char {
    reply(std::panic::catch_unwind(|| {
        fixture(port, unsafe { bytes(body, len) }?, timeout_ms)
    }))
}
/// # Safety
/// Same borrowed span contract as transport_fixture. Local-only TLS probe.
#[no_mangle]
pub unsafe extern "C" fn transport_fixture_tls(
    body: *const u8,
    len: usize,
    port: u16,
    timeout_ms: u64,
) -> *mut c_char {
    reply(std::panic::catch_unwind(|| {
        fixture_tls(port, unsafe { bytes(body, len) }?, timeout_ms)
    }))
}
/// # Safety
/// Pointer is null or an outstanding result from this library. Free once.
#[no_mangle]
pub unsafe extern "C" fn transport_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod stream_tests;
