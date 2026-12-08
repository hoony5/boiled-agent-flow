//! Fixed-origin streaming HTTP for Batch, probe and stored-response recovery.
//! Handle registry does not hold its global lock during network reads.
use super::{agent, bytes, deadline, expired, reply, timeout, LIMIT, NETWORK};
use boiled_evidence_core::{
    common::{require, Result},
    strict_json,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    ffi::c_char,
    io::Read,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Instant,
};
use ureq::{
    http::{HeaderValue, Response},
    Body,
};

const BASE: &str = "https://api.openai.com";
fn identifier(s: &str, prefix: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len())
        && s.starts_with(prefix)
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn batch(s: &str) -> bool {
    identifier(s, "batch_", 5, 160)
}
fn file(s: &str) -> bool {
    identifier(s, "file-", 5, 160) || identifier(s, "file_", 5, 160)
}
fn response(s: &str) -> bool {
    identifier(s, "resp_", 6, 165)
}
fn allowed(method: &str, path: &str) -> bool {
    match (method, path) {
        ("POST", "/v1/responses" | "/v1/responses/input_tokens" | "/v1/batches" | "/v1/files")
        | ("GET", "/v1/batches?limit=1") => true,
        ("POST", p) => p
            .strip_prefix("/v1/batches/")
            .and_then(|s| s.strip_suffix("/cancel"))
            .is_some_and(batch),
        ("GET", p) => {
            p.strip_prefix("/v1/batches/").is_some_and(batch)
                || p.strip_prefix("/v1/files/")
                    .and_then(|s| s.strip_suffix("/content"))
                    .is_some_and(file)
                || p.strip_prefix("/v1/responses/").is_some_and(|s| {
                    response(s)
                        || s.strip_suffix("/input_items?order=desc&limit=1")
                            .is_some_and(response)
                })
        }
        _ => false,
    }
}
#[derive(Debug)]
struct Metadata<'a> {
    method: &'a str,
    path: &'a str,
    content_type: Option<&'a str>,
    accept: Option<&'a str>,
    client_id: Option<&'a str>,
    cache_control: Option<&'a str>,
}
fn optional<'a>(v: &'a Value, name: &str) -> Result<Option<&'a str>> {
    match v.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        _ => Err("invalid_transport_metadata".into()),
    }
}
fn metadata(v: &Value) -> Result<Metadata<'_>> {
    let method = v["method"].as_str().ok_or("invalid_transport_route")?;
    let path = v["path"].as_str().ok_or("invalid_transport_route")?;
    require(allowed(method, path), "invalid_transport_route")?;
    let content_type = optional(v, "content_type")?;
    let accept = optional(v, "accept")?;
    let client_id = optional(v, "client_id")?;
    require(
        accept.is_none_or(|s| matches!(s, "text/event-stream" | "application/json")),
        "invalid_transport_header",
    )?;
    require(
        client_id.is_none_or(|s| {
            s.len() == 35 && s.starts_with("af-") && s[3..].bytes().all(|b| b.is_ascii_hexdigit())
        }),
        "invalid_transport_header",
    )?;
    let content_ok = match (method, path, content_type) {
        ("GET", _, None) => true,
        ("POST", "/v1/files", Some(s)) => s
            .strip_prefix("multipart/form-data; boundary=agentflow")
            .is_some_and(|b| b.len() == 32 && b.bytes().all(|x| x.is_ascii_hexdigit())),
        ("POST", _, Some("application/json")) => true,
        _ => false,
    };
    require(content_ok, "invalid_transport_header")?;
    Ok(Metadata {
        method,
        path,
        content_type,
        accept,
        client_id,
        cache_control: None,
    })
}
fn send(
    url: &str,
    m: &Metadata,
    key: &str,
    body: &[u8],
    ms: u64,
    tls: ureq::tls::TlsConfig,
) -> Result<(Response<Body>, Option<Instant>)> {
    require(
        !key.is_empty() && key.bytes().all(|b| (33..=126).contains(&b)),
        "invalid_transport_credential",
    )?;
    require(
        m.method != "GET" || body.is_empty(),
        "invalid_transport_body",
    )?;
    let limit = timeout(ms);
    let end = deadline(limit)?;
    let client = agent(limit, tls);
    let mut authorization = HeaderValue::from_str(&format!("Bearer {key}"))
        .map_err(|_| "invalid_transport_credential")?;
    authorization.set_sensitive(true);
    let mut req = ureq::http::Request::builder()
        .method(m.method)
        .uri(url)
        .header("Authorization", authorization);
    for (name, value) in [
        ("Content-Type", m.content_type),
        ("Accept", m.accept),
        ("X-Client-Request-Id", m.client_id),
        ("Cache-Control", m.cache_control),
    ] {
        if let Some(value) = value {
            req = req.header(name, value);
        }
    }
    let req = req.body(body).map_err(|_| "invalid_transport_header")?;
    let response = client
        .run(req)
        .map_err(|_| if expired(end) { LIMIT } else { NETWORK })?;
    Ok((response, end))
}
/// An owned streaming response. Dropping it closes the response body; no
/// process-global handle or foreign-language adapter is required.
pub struct StreamingResponse {
    pub status: u16,
    pub content_type: Option<String>,
    pub request_id: Option<String>,
    body: ureq::BodyReader<'static>,
    end: Option<Instant>,
}
impl StreamingResponse {
    fn new(response: Response<Body>, end: Option<Instant>) -> Self {
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        Self {
            status: response.status().as_u16(),
            content_type: header("content-type"),
            request_id: header("x-request-id"),
            body: response.into_body().into_reader(),
            end,
        }
    }

    /// Read at most 64 KiB. Errors never expose response bytes or credentials.
    pub fn read_chunk(&mut self, buf: &mut [u8]) -> Result<usize> {
        require(buf.len() <= 65536, "invalid_transport_buffer")?;
        require(!expired(self.end), LIMIT)?;
        let n = self.body.read(buf).map_err(|_| NETWORK)?;
        require(!expired(self.end), LIMIT)?;
        Ok(n)
    }
}
impl Read for StreamingResponse {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let len = buf.len().min(65536);
        self.read_chunk(&mut buf[..len])
            .map_err(std::io::Error::other)
    }
}
type Handle = Arc<Mutex<StreamingResponse>>;
static READERS: OnceLock<Mutex<BTreeMap<u64, Handle>>> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(1);
fn readers() -> &'static Mutex<BTreeMap<u64, Handle>> {
    READERS.get_or_init(|| Mutex::new(BTreeMap::new()))
}
pub(crate) fn register(reader: StreamingResponse) -> Result<Value> {
    let status = reader.status;
    let content = reader.content_type.clone();
    let request_id = reader.request_id.clone();
    let key = NEXT
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| "transport_handle_exhausted")?;
    readers()
        .lock()
        .map_err(|_| "transport_registry_error")?
        .insert(key, Arc::new(Mutex::new(reader)));
    Ok(json!({"handle":key,"status":status,"content_type":content,"request_id":request_id}))
}
pub(crate) fn authority_get(
    url: &str,
    key: &str,
    ms: u64,
    no_store: bool,
) -> Result<StreamingResponse> {
    authority_get_with_tls(url, key, ms, no_store, ureq::tls::TlsConfig::default())
}
pub(crate) fn authority_get_with_tls(
    url: &str,
    key: &str,
    ms: u64,
    no_store: bool,
    tls: ureq::tls::TlsConfig,
) -> Result<StreamingResponse> {
    require(ms > 0 && ms <= 30_000, "invalid_authority_timeout")?;
    let m = Metadata {
        method: "GET",
        path: "",
        content_type: None,
        accept: Some("application/json"),
        client_id: None,
        cache_control: no_store.then_some("no-store"),
    };
    let (response, end) = send(url, &m, key, b"", ms, tls)?;
    Ok(StreamingResponse::new(response, end))
}
fn open(
    raw: &[u8],
    body: &[u8],
    key: &str,
    ms: u64,
    fixture: Option<u16>,
) -> Result<StreamingResponse> {
    let v = strict_json::object(raw)?;
    let m = metadata(&v)?;
    let origin = match fixture {
        Some(p) if p > 0 => format!("http://127.0.0.1:{p}"),
        Some(_) => return Err("invalid_fixture_port".into()),
        None => BASE.to_owned(),
    };
    let (response, end) = send(
        &format!("{}{}", origin, m.path),
        &m,
        key,
        body,
        ms,
        ureq::tls::TlsConfig::default(),
    )?;
    Ok(StreamingResponse::new(response, end))
}
/// The caller authorizes the exact request and supplies its credential.
pub fn open_response(
    metadata_json: &[u8],
    body: &[u8],
    key: &str,
    timeout_ms: u64,
) -> Result<StreamingResponse> {
    open(metadata_json, body, key, timeout_ms, None)
}
/// A literal loopback HTTP fixture uses a fixed dummy credential only.
pub fn fixture_response(
    metadata_json: &[u8],
    body: &[u8],
    port: u16,
    timeout_ms: u64,
) -> Result<StreamingResponse> {
    open(
        metadata_json,
        body,
        "local-fixture-only",
        timeout_ms,
        Some(port),
    )
}
fn close(handle: u64) -> Result<()> {
    readers()
        .lock()
        .map_err(|_| "transport_registry_error")?
        .remove(&handle);
    Ok(())
}
fn read(handle: u64, buf: &mut [u8]) -> Result<usize> {
    let handle = readers()
        .lock()
        .map_err(|_| "transport_registry_error")?
        .get(&handle)
        .cloned()
        .ok_or("invalid_transport_handle")?;
    let mut reader = handle.lock().map_err(|_| "transport_reader_error")?;
    reader.read_chunk(buf)
}
/// # Safety
/// Borrowed metadata/body/key spans must be readable until return.
/// Returned JSON freed by transport_free. A successful handle must be closed.
#[no_mangle]
pub unsafe extern "C" fn transport_open(
    meta: *const u8,
    ml: usize,
    body: *const u8,
    bl: usize,
    key: *const u8,
    kl: usize,
    ms: u64,
) -> *mut c_char {
    reply(std::panic::catch_unwind(|| {
        let key = std::str::from_utf8(unsafe { bytes(key, kl) }?)
            .map_err(|_| "invalid_transport_credential")?;
        open(
            unsafe { bytes(meta, ml) }?,
            unsafe { bytes(body, bl) }?,
            key,
            ms,
            None,
        )
        .and_then(register)
    }))
}
/// # Safety
/// Same as transport_open, except fixed loopback and dummy credential.
#[no_mangle]
pub unsafe extern "C" fn transport_open_fixture(
    meta: *const u8,
    ml: usize,
    body: *const u8,
    bl: usize,
    port: u16,
    ms: u64,
) -> *mut c_char {
    reply(std::panic::catch_unwind(|| {
        open(
            unsafe { bytes(meta, ml) }?,
            unsafe { bytes(body, bl) }?,
            "local-fixture-only",
            ms,
            Some(port),
        )
        .and_then(register)
    }))
}
/// # Safety
/// buf points to len writable bytes. Returns byte count, 0 EOF, -1 failure.
/// The caller must serialize reads/close on the same handle.
#[no_mangle]
pub unsafe extern "C" fn transport_read(handle: u64, buf: *mut u8, len: usize) -> isize {
    match std::panic::catch_unwind(|| {
        require(!buf.is_null() && len <= 65536, "invalid_transport_buffer")?;
        read(handle, unsafe { std::slice::from_raw_parts_mut(buf, len) })
    }) {
        Ok(Ok(n)) => n as isize,
        _ => -1,
    }
}
#[no_mangle]
pub extern "C" fn transport_close(handle: u64) -> i32 {
    match std::panic::catch_unwind(|| close(handle)) {
        Ok(Ok(())) => 0,
        _ => -1,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_routes_only() {
        for (m, p) in [
            ("POST", "/v1/responses"),
            ("GET", "/v1/responses/resp_ok"),
            (
                "GET",
                "/v1/responses/resp_ok/input_items?order=desc&limit=1",
            ),
            ("GET", "/v1/files/file-ok/content"),
            ("POST", "/v1/batches/batch_ok/cancel"),
            ("GET", "/v1/batches?limit=1"),
        ] {
            assert!(allowed(m, p));
        }
        for (m, p) in [
            ("DELETE", "/v1/responses"),
            ("GET", "/v1/responses"),
            ("POST", "/v1/files/file-ok/content"),
            ("GET", "//other/v1/batches"),
            ("GET", "/v1/batches/batch_ok%2fother"),
            ("GET", "/v1/responses/resp_ok?x=1"),
            ("GET", "/v1/batches/batch_../cancel"),
            ("GET", "/v1/organization/costs"),
            ("GET", "/v1/auth/session/validate"),
        ] {
            assert!(!allowed(m, p));
        }
    }
    #[test]
    fn reject_header_drift() {
        for v in [
            json!({"method":"POST","path":"/v1/responses","content_type":"application/json\r\nX-Other: x"}),
            json!({"method":"GET","path":"/v1/batches?limit=1","client_id":"bad"}),
            json!({"method":"POST","path":"/v1/files","content_type":"application/json"}),
        ] {
            assert!(metadata(&v).is_err());
        }
    }
}
