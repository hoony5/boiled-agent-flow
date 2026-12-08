//! Separate read-only credential boundaries. No provider execution or local
//! identity/billing authority. Only the host may choose the trusted Auth URL.
use crate::{bytes, raw, reply};
use boiled_evidence_core::common::{require, Result};
use raw::StreamingResponse;
use std::{collections::BTreeSet, ffi::c_char};
use ureq::http::Uri;
const ADMIN: &str = "https://api.openai.com";
const AUTH_PATH: &str = "/v1/auth/session/validate";

fn ascii_url(url: &str) -> bool {
    (1..=4096).contains(&url.len())
        && url
            .bytes()
            .all(|b| (33..=126).contains(&b) && b != b'\\' && b != b'#')
}
fn project(value: &str) -> bool {
    value.strip_prefix("proj_").is_some_and(|id| {
        (3..=120).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}
fn query_valid(query: &str) -> bool {
    let allowed = [
        "start_time",
        "end_time",
        "bucket_width",
        "limit",
        "group_by%5B%5D",
        "project_ids%5B%5D",
        "page",
    ];
    let mut seen = BTreeSet::new();
    query.split('&').all(|pair| {
        let Some((k, v)) = pair.split_once('=') else {
            return false;
        };
        allowed.contains(&k)
            && seen.insert(k)
            && !v.is_empty()
            && match k {
                "start_time" | "end_time" | "limit" => v.bytes().all(|b| b.is_ascii_digit()),
                "bucket_width" => v == "1d",
                "group_by%5B%5D" => v == "project_id",
                "project_ids%5B%5D" => project(v),
                "page" => encoded(v),
                _ => false,
            }
    })
}
fn encoded(s: &str) -> bool {
    let mut b = s.bytes();
    while let Some(x) = b.next() {
        if x == b'%' {
            if !b.next().is_some_and(|c| c.is_ascii_hexdigit())
                || !b.next().is_some_and(|c| c.is_ascii_hexdigit())
            {
                return false;
            }
        } else if !x.is_ascii_alphanumeric() && !matches!(x, b'_' | b'-' | b'.' | b'~' | b'+') {
            return false;
        }
    }
    true
}
fn admin_path(path: &str) -> Result<()> {
    require(ascii_url(path), "invalid_admin_route")?;
    let ok = match path.split_once('?') {
        Some(("/v1/organization/costs", q)) => query_valid(q),
        Some(_) => false,
        None => {
            path == "/v1/organization/costs"
                || path
                    .strip_prefix("/v1/organization/projects/")
                    .is_some_and(project)
        }
    };
    require(ok, "invalid_admin_route")
}
fn bearer(key: &str, max: usize) -> Result<()> {
    require(
        (16..=max).contains(&key.len()) && key.bytes().all(|b| (33..=126).contains(&b)),
        "invalid_authority_credential",
    )
}
fn admin(path: &str, key: &str, ms: u64, fixture: Option<u16>) -> Result<StreamingResponse> {
    admin_path(path)?;
    bearer(key, 1024)?;
    let base = match fixture {
        Some(p) if p > 0 => format!("http://127.0.0.1:{p}"),
        Some(_) => return Err("invalid_fixture_port".into()),
        None => ADMIN.into(),
    };
    raw::authority_get(&format!("{base}{path}"), key, ms, false)
}
/// A separate read-only admin route, authorized by the host.
pub fn admin_response(path: &str, key: &str, timeout_ms: u64) -> Result<StreamingResponse> {
    admin(path, key, timeout_ms, None)
}
pub fn admin_fixture_response(path: &str, port: u16, timeout_ms: u64) -> Result<StreamingResponse> {
    admin(path, "local-fixture-only", timeout_ms, Some(port))
}
fn auth_url(url: &str, pin: &str, allow_http: bool) -> Result<String> {
    require(url == pin && ascii_url(url), "invalid_auth_authority_pin")?;
    let uri: Uri = url.parse().map_err(|_| "invalid_auth_authority_url")?;
    let authority = uri.authority().ok_or("invalid_auth_authority_url")?;
    let host = uri.host().ok_or("invalid_auth_authority_url")?;
    require(
        !authority.as_str().contains('@')
            && uri.path() == AUTH_PATH
            && uri.query().is_none()
            && !host.contains('%')
            && !host.is_empty(),
        "invalid_auth_authority_url",
    )?;
    let literal = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    require(
        host.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']')),
        "invalid_auth_authority_url",
    )?;
    let port = authority_port(authority.as_str(), host)?;
    match uri.scheme_str() {
        Some("https") => Ok(url.into()),
        Some("http")
            if allow_http && matches!(literal.as_str(), "127.0.0.1" | "::1" | "localhost") =>
        {
            // Never resolve a loopback test hostname through an ambient DNS service.
            let host = if literal == "::1" {
                "[::1]"
            } else {
                "127.0.0.1"
            };
            let port = port.ok_or("invalid_auth_authority_url")?;
            Ok(format!("http://{host}:{port}{AUTH_PATH}"))
        }
        _ => Err("invalid_auth_authority_scheme".into()),
    }
}
fn authority_port(authority: &str, host: &str) -> Result<Option<u16>> {
    let suffix = authority
        .strip_prefix(host)
        .ok_or("invalid_auth_authority_url")?;
    if suffix.is_empty() {
        return Ok(None);
    }
    let digits = suffix
        .strip_prefix(':')
        .ok_or("invalid_auth_authority_url")?;
    require(
        !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()),
        "invalid_auth_authority_url",
    )?;
    let value = digits
        .parse::<u16>()
        .map_err(|_| "invalid_auth_authority_url")?;
    require(value > 0, "invalid_auth_authority_url")?;
    Ok(Some(value))
}
/// Pin must be derived from trusted host configuration. HTTP is synthetic
/// loopback only and must be explicitly enabled.
pub fn auth_response(
    url: &str,
    pin: &str,
    key: &str,
    ms: u64,
    allow_http: bool,
) -> Result<StreamingResponse> {
    let url = auth_url(url, pin, allow_http)?;
    bearer(key, 8192)?;
    raw::authority_get(&url, key, ms, true)
}

fn fixture_tls_config(url: &str, pin: &str, ca: &[u8]) -> Result<ureq::tls::TlsConfig> {
    use ureq::tls::{Certificate, RootCerts, TlsConfig};
    auth_url(url, pin, false)?;
    let uri: Uri = url.parse().map_err(|_| "invalid_auth_authority_url")?;
    require(
        uri.scheme_str() == Some("https")
            && uri.host() == Some("127.0.0.1")
            && uri.port_u16().is_some(),
        "invalid_auth_tls_fixture_origin",
    )?;
    require(
        !ca.is_empty() && ca.len() <= 16_384,
        "invalid_auth_tls_fixture_ca",
    )?;
    let cert = Certificate::from_der(ca).to_owned();
    Ok(TlsConfig::builder()
        .root_certs(RootCerts::Specific(std::sync::Arc::new(vec![cert])))
        .build())
}
/// Per-call test trust, literal loopback only; never mutates production roots.
pub fn auth_tls_fixture_response(
    url: &str,
    pin: &str,
    key: &str,
    ca: &[u8],
    ms: u64,
) -> Result<StreamingResponse> {
    let tls = fixture_tls_config(url, pin, ca)?;
    bearer(key, 8192)?;
    raw::authority_get_with_tls(url, key, ms, true, tls)
}

/// # Safety
/// Borrowed readable spans, synchronous call. Explicit test CA is scoped to a
/// pinned literal loopback HTTPS authority; normal hostname and chain checks
/// remain mandatory. No production root-store mutation.
#[no_mangle]
pub unsafe extern "C" fn transport_auth_tls_fixture(
    url: *const u8,
    ul: usize,
    pin: *const u8,
    pl: usize,
    key: *const u8,
    kl: usize,
    ca: *const u8,
    cl: usize,
    ms: u64,
) -> *mut c_char {
    reply(std::panic::catch_unwind(|| {
        let url = unsafe { str_span(url, ul) }?;
        let pin = unsafe { str_span(pin, pl) }?;
        let key = unsafe { str_span(key, kl) }?;
        auth_tls_fixture_response(url, pin, key, unsafe { bytes(ca, cl) }?, ms)
            .and_then(raw::register)
    }))
}
unsafe fn str_span<'a>(ptr: *const u8, len: usize) -> Result<&'a str> {
    std::str::from_utf8(unsafe { bytes(ptr, len) }?)
        .map_err(|_| "invalid_authority_encoding".into())
}
/// # Safety
/// All spans are readable until return. Free JSON via transport_free; close any handle.
#[no_mangle]
pub unsafe extern "C" fn transport_admin_open(
    path: *const u8,
    pl: usize,
    key: *const u8,
    kl: usize,
    ms: u64,
) -> *mut c_char {
    reply(std::panic::catch_unwind(|| {
        admin_response(
            unsafe { str_span(path, pl) }?,
            unsafe { str_span(key, kl) }?,
            ms,
        )
        .and_then(raw::register)
    }))
}
/// # Safety
/// Local loopback fixture with dummy credential. Same span/handle ownership contract.
#[no_mangle]
pub unsafe extern "C" fn transport_admin_fixture(
    path: *const u8,
    pl: usize,
    port: u16,
    ms: u64,
) -> *mut c_char {
    reply(std::panic::catch_unwind(|| {
        admin_fixture_response(unsafe { str_span(path, pl) }?, port, ms).and_then(raw::register)
    }))
}
/// # Safety
/// All spans are borrowed until return. The pin must come from trusted host
/// configuration, not the request being authorized. HTTP is synthetic loopback only.
/// Free response JSON via transport_free; close any handle.
#[no_mangle]
pub unsafe extern "C" fn transport_auth_open(
    url: *const u8,
    ul: usize,
    pin: *const u8,
    pl: usize,
    key: *const u8,
    kl: usize,
    ms: u64,
    allow_http: u8,
) -> *mut c_char {
    reply(std::panic::catch_unwind(|| {
        require(allow_http <= 1, "invalid_auth_fixture_flag")?;
        auth_response(
            unsafe { str_span(url, ul) }?,
            unsafe { str_span(pin, pl) }?,
            unsafe { str_span(key, kl) }?,
            ms,
            allow_http == 1,
        )
        .and_then(raw::register)
    }))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixture_ca_cannot_change_remote_trust_or_admit_http() {
        for url in [
            "https://example.invalid/v1/auth/session/validate",
            "https://localhost:4567/v1/auth/session/validate",
            "https://127.0.0.1/v1/auth/session/validate",
            "http://127.0.0.1:4567/v1/auth/session/validate",
        ] {
            assert!(fixture_tls_config(url, url, &[1]).is_err());
        }
        let url = "https://127.0.0.1:4567/v1/auth/session/validate";
        assert!(fixture_tls_config(url, "https://elsewhere.invalid", &[1]).is_err());
        assert!(fixture_tls_config(url, url, &[]).is_err());
        assert!(fixture_tls_config(url, url, &vec![0; 16385]).is_err());
    }
    #[test]
    fn admin_paths_are_separate_and_read_only() {
        assert!(admin_path("/v1/organization/projects/proj_abc").is_ok());
        assert!(admin_path("/v1/organization/costs?start_time=100&end_time=200&bucket_width=1d&limit=180&group_by%5B%5D=project_id&project_ids%5B%5D=proj_abc&page=%2B%3D").is_ok());
        for p in [
            "/v1/responses",
            "/v1/organization/projects/proj_abc/other",
            "/v1/organization/costs?other=1",
            "/v1/organization/costs?page=a&page=b",
            "/v1/organization/costs?page=%zz",
            "/v1/organization/projects/proj_abc?x=1",
            "//elsewhere/v1/organization/costs",
        ] {
            assert!(admin_path(p).is_err(), "{p}");
        }
    }
    #[test]
    fn auth_requires_exact_pin_and_safe_scheme() {
        let pin = "https://example.invalid/v1/auth/session/validate";
        assert_eq!(auth_url(pin, pin, false).unwrap(), pin);
        assert!(auth_url(pin, "https://other.invalid/v1/auth/session/validate", false).is_err());
        for url in [
            "http://example.invalid/v1/auth/session/validate",
            "https://user@host/v1/auth/session/validate",
            "https://host/v1/auth/session/validate?x=1",
            "https://host/v1/auth/session/validate#x",
            "https://host/v1/auth/other",
            "http://127.0.0.2/v1/auth/session/validate",
            "http://localhost/v1/auth/session/validate",
            "https://host:65536/v1/auth/session/validate",
            "https://host:0/v1/auth/session/validate",
        ] {
            assert!(auth_url(url, url, true).is_err(), "{url}");
        }
        let local = "http://localhost:4567/v1/auth/session/validate";
        assert!(auth_url(local, local, false).is_err());
        assert_eq!(
            auth_url(local, local, true).unwrap(),
            "http://127.0.0.1:4567/v1/auth/session/validate"
        );
    }
}
