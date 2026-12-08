//! Real sockets; all destinations are literal loopback, all credentials synthetic.
use boiled_transport::{admin_fixture_response, auth_response, fixture, fixture_response};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    thread::{self, JoinHandle},
    time::Duration,
};

const BODY: &[u8] = br#"{"model":"fixture","stream":true}"#;
const COMPLETE: &[u8] = b"data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"id\":\"fixture\"}}\n\n";
const KEY: &str = "synthetic-auth-key-123456";
const AUTH_PATH: &str = "/v1/auth/session/validate";

fn openssl() -> std::path::PathBuf {
    if let Ok(result) = std::process::Command::new("openssl")
        .arg("version")
        .output()
    {
        if result.status.success() {
            return "openssl".into();
        }
    }
    #[cfg(windows)]
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        let bundled = std::path::PathBuf::from(program_files).join("Git/usr/bin/openssl.exe");
        if bundled.is_file() {
            return bundled;
        }
    }
    panic!("OpenSSL CLI is required for the ephemeral TLS fixture; no static test keys are stored");
}

fn certificate(san: &str) -> (Vec<u8>, std::sync::Arc<rustls::ServerConfig>) {
    let d = tempfile::tempdir().unwrap();
    let exe = openssl();
    let run = |args: &[&str]| {
        let result = std::process::Command::new(&exe)
            .args(args)
            .current_dir(d.path())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    run(&[
        "req",
        "-x509",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-nodes",
        "-keyout",
        "ca-key.pem",
        "-out",
        "ca.pem",
        "-days",
        "1",
        "-subj",
        "/CN=Ephemeral test CA",
        "-addext",
        "basicConstraints=critical,CA:TRUE",
        "-addext",
        "keyUsage=critical,keyCertSign,cRLSign",
    ]);
    run(&[
        "req",
        "-new",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-nodes",
        "-keyout",
        "leaf-key.pem",
        "-out",
        "leaf.csr",
        "-subj",
        "/CN=Ephemeral test server",
    ]);
    std::fs::write(d.path().join("leaf.ext"),format!("basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName={san}\n")).unwrap();
    run(&[
        "x509",
        "-req",
        "-in",
        "leaf.csr",
        "-CA",
        "ca.pem",
        "-CAkey",
        "ca-key.pem",
        "-CAcreateserial",
        "-out",
        "leaf.pem",
        "-days",
        "1",
        "-extfile",
        "leaf.ext",
    ]);
    run(&["x509", "-in", "ca.pem", "-outform", "DER", "-out", "ca.der"]);
    run(&[
        "x509", "-in", "leaf.pem", "-outform", "DER", "-out", "leaf.der",
    ]);
    run(&[
        "pkcs8",
        "-topk8",
        "-nocrypt",
        "-in",
        "leaf-key.pem",
        "-outform",
        "DER",
        "-out",
        "leaf-key.der",
    ]);
    let ca = std::fs::read(d.path().join("ca.der")).unwrap();
    let leaf = std::fs::read(d.path().join("leaf.der")).unwrap();
    let key = std::fs::read(d.path().join("leaf-key.der")).unwrap();
    let config = rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![rustls::pki_types::CertificateDer::from(leaf)],
        rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(key)),
    )
    .unwrap();
    (ca, std::sync::Arc::new(config))
}
fn tls_server(
    config: std::sync::Arc<rustls::ServerConfig>,
    good: bool,
) -> (u16, JoinHandle<Option<Request>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        tcp.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut conn = rustls::ServerConnection::new(config).unwrap();
        while conn.is_handshaking() {
            if conn.complete_io(&mut tcp).is_err() {
                assert!(!good);
                return None;
            }
        }
        assert!(good, "untrusted certificate was accepted");
        let mut stream = rustls::StreamOwned::new(conn, tcp);
        let call = request(&mut stream);
        respond(&mut stream, 200, "application/json", b"{}", "");
        Some(call)
    });
    (port, task)
}

#[test]
fn explicit_tls_fixture_trust_is_scoped_and_hostname_verified() {
    use boiled_transport::auth_tls_fixture_response;
    let (ca, config) = certificate("IP:127.0.0.1");
    let (port, task) = tls_server(config.clone(), true);
    let url = format!("https://127.0.0.1:{port}{AUTH_PATH}");
    let mut r = auth_tls_fixture_response(&url, &url, KEY, &ca, 3000).unwrap();
    let mut body = Vec::new();
    r.read_to_end(&mut body).unwrap();
    assert_eq!(body, b"{}");
    let call = task.join().unwrap().unwrap();
    assert_eq!(call.headers["cache-control"], "no-store");
    let (port, task) = tls_server(config, false);
    let url = format!("https://127.0.0.1:{port}{AUTH_PATH}");
    assert!(auth_response(&url, &url, KEY, 3000, false).is_err());
    assert!(task.join().unwrap().is_none());
    let (ca, config) = certificate("IP:127.0.0.2");
    let (port, task) = tls_server(config, false);
    let url = format!("https://127.0.0.1:{port}{AUTH_PATH}");
    assert!(auth_tls_fixture_response(&url, &url, KEY, &ca, 3000).is_err());
    assert!(task.join().unwrap().is_none());
}

#[derive(Debug)]
struct Request {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}
fn request(stream: &mut impl Read) -> Request {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap().to_owned();
    let path = parts.next().unwrap().to_owned();
    let mut headers = BTreeMap::<String, String>::new();
    loop {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        let (name, value) = line.split_once(':').unwrap();
        headers.insert(name.to_ascii_lowercase(), value.trim().into());
    }
    let mut body = vec![
        0;
        headers
            .get("content-length")
            .map_or(0, |v| v.parse().unwrap())
    ];
    reader.read_exact(&mut body).unwrap();
    Request {
        method,
        path,
        headers,
        body,
    }
}
fn respond(stream: &mut impl Write, status: u16, content_type: &str, bytes: &[u8], headers: &str) {
    let _ = write!(stream, "HTTP/1.1 {status} Fixture\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n", bytes.len());
    let _ = stream.write_all(bytes);
    let _ = stream.flush();
}
fn server(handler: impl FnOnce(&mut TcpStream) + Send + 'static) -> (u16, JoinHandle<Request>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = thread::spawn(move || {
        // Bound the fixture itself, including a rejected request.
        listener.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "fixture never received request"
                    );
                    thread::sleep(Duration::from_millis(2));
                }
                Err(e) => panic!("{e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let call = request(&mut stream);
        handler(&mut stream);
        call
    });
    (port, task)
}
fn expect_error<T>(value: Result<T, String>, reason: &str) {
    assert!(
        matches!(value, Err(e) if e.contains(reason)),
        "expected {reason}"
    );
}
fn meta(method: &str, path: &str) -> Value {
    if method == "POST" {
        json!({"method":method,"path":path,"content_type":"application/json"})
    } else {
        json!({"method":method,"path":path})
    }
}

#[test]
fn sse_request_and_receipt_are_exact() {
    let (port, task) = server(|stream| {
        let mut raw =
            b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"private\"}\n\n".to_vec();
        raw.extend(COMPLETE);
        respond(stream, 200, "text/event-stream", &raw, "");
    });
    let result = fixture(port, BODY, 3000).unwrap();
    assert_eq!(result["response"]["id"], "fixture");
    assert_eq!(result["summary"]["event_count"], 2);
    assert_eq!(result["summary"]["delta_utf8_bytes"], 7);
    assert!(!result["summary"].to_string().contains("private"));
    let call = task.join().unwrap();
    assert_eq!(
        (
            call.method.as_str(),
            call.path.as_str(),
            call.body.as_slice()
        ),
        ("POST", "/v1/responses", BODY)
    );
    assert_eq!(call.headers["authorization"], "Bearer local-fixture-only");
}

#[test]
fn sse_http_failures_and_limits_are_closed_and_redacted() {
    let cases: Vec<(u16,&str,Vec<u8>,&str)> = vec![
        (401,"application/json",b"private".to_vec(),"http_401"),
        (429,"application/json",b"private".to_vec(),"http_429"),
        (500,"application/json",b"private".to_vec(),"http_500"),
        (400,"application/json",br#"{"error":{"param":"reasoning.effort","code":"unsupported_value","message":"private"}}"#.to_vec(),"reasoning_effort_unsupported"),
        (400,"application/json",br#"{"error":{"param":"other","param":"reasoning.effort","code":"unsupported_value"}}"#.to_vec(),"http_400"),
        (200,"application/json",COMPLETE.to_vec(),"sse_required"),
        (200,"text/event-stream",b"data: {".to_vec(),"truncated_frame"),
        (200,"text/event-stream",[b"data: ".as_slice(), &vec![b'x';10_000_020],b"\n\n"].concat(),"responses_sse_frame_limit"),
    ];
    for (status, media, raw, reason) in cases {
        let (port, task) = server(move |s| respond(s, status, media, &raw, ""));
        let error = fixture(port, BODY, 5000).unwrap_err();
        assert!(error.contains(reason), "{error}");
        assert!(!error.contains("private"));
        assert_eq!(task.join().unwrap().body, BODY);
    }
    expect_error(fixture(0, BODY, 100), "invalid_fixture_port");
}

#[test]
fn disconnect_and_deadline_do_not_resend() {
    let (port, task) = server(|_| {});
    expect_error(fixture(port, BODY, 1000), "transport_error");
    assert_eq!(task.join().unwrap().body, BODY);
    let (port, task) = server(|s| {
        thread::sleep(Duration::from_millis(300));
        respond(s, 200, "text/event-stream", COMPLETE, "");
    });
    let err = fixture(port, BODY, 70).unwrap_err();
    assert!(err.contains("runtime_limit") || err.contains("transport_error"));
    assert_eq!(task.join().unwrap().body, BODY);
}

#[test]
fn raw_upload_and_download_are_byte_exact() {
    let raw = b"fixture-upload\x00\xff";
    let media = format!("multipart/form-data; boundary=agentflow{}", "a".repeat(32));
    let meta = json!({"method":"POST","path":"/v1/files","content_type":media});
    let (port, task) = server(|s| {
        respond(
            s,
            200,
            "application/json",
            b"{}",
            "X-Request-ID: req-local\r\n",
        )
    });
    let mut response = fixture_response(meta.to_string().as_bytes(), raw, port, 3000).unwrap();
    assert_eq!(response.request_id.as_deref(), Some("req-local"));
    let mut received = Vec::new();
    response.read_to_end(&mut received).unwrap();
    assert_eq!(received, b"{}");
    let call = task.join().unwrap();
    assert_eq!(call.body, raw);
    assert_eq!(call.headers["content-type"], media);
    let bytes: Vec<_> = (0..2_097_152).map(|i| i as u8).collect();
    let copy = bytes.clone();
    let (port, task) = server(move |s| respond(s, 200, "application/octet-stream", &copy, ""));
    let mut r = fixture_response(
        meta_get("/v1/files/file-ok/content").as_bytes(),
        b"",
        port,
        3000,
    )
    .unwrap();
    let mut actual = Vec::new();
    let mut chunk = [0; 65536];
    loop {
        let n = r.read_chunk(&mut chunk).unwrap();
        if n == 0 {
            break;
        }
        actual.extend_from_slice(&chunk[..n]);
    }
    assert_eq!(actual, bytes);
    assert_eq!(task.join().unwrap().method, "GET");
}
fn meta_get(path: &str) -> String {
    meta("GET", path).to_string()
}

#[test]
fn early_stream_observation_and_independent_readers() {
    let (send, recv) = std::sync::mpsc::channel();
    let first = b"data: created\n\n";
    let last = b"data: completed\n\n";
    let (port, task) = server(move |s| {
        write!(s,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",first.len()+last.len()).unwrap();
        s.write_all(first).unwrap();
        s.flush().unwrap();
        recv.recv_timeout(Duration::from_secs(3)).unwrap();
        s.write_all(last).unwrap();
    });
    let metadata = json!({"method":"POST","path":"/v1/responses","content_type":"application/json","accept":"text/event-stream","client_id":format!("af-{}","b".repeat(32))});
    let mut r = BufReader::new(
        fixture_response(metadata.to_string().as_bytes(), BODY, port, 4000).unwrap(),
    );
    let mut early = vec![0; first.len()];
    r.read_exact(&mut early).unwrap();
    assert_eq!(early, first);
    let (port2, task2) = server(|s| respond(s, 200, "application/json", b"{}", ""));
    let mut second = fixture_response(
        meta_get("/v1/responses/resp_ok/input_items?order=desc&limit=1").as_bytes(),
        b"",
        port2,
        3000,
    )
    .unwrap();
    let mut all = Vec::new();
    second.read_to_end(&mut all).unwrap();
    assert_eq!(all, b"{}");
    send.send(()).unwrap();
    all.clear();
    r.read_to_end(&mut all).unwrap();
    assert_eq!(all, last);
    let call = task.join().unwrap();
    assert_eq!(
        call.headers["x-client-request-id"],
        metadata["client_id"].as_str().unwrap()
    );
    assert_eq!(task2.join().unwrap().method, "GET");
}

#[test]
fn redirect_and_authority_routes_remain_separate() {
    let target = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    target.set_nonblocking(true).unwrap();
    let address = target.local_addr().unwrap();
    for kind in ["fused", "raw", "auth"] {
        let (port, task) = server(move |s| {
            respond(
                s,
                307,
                "application/json",
                b"",
                &format!("Location: http://{address}{AUTH_PATH}\r\n"),
            )
        });
        let url = format!("http://127.0.0.1:{port}{AUTH_PATH}");
        match kind {
            "fused" => expect_error(fixture(port, BODY, 3000), "http_307"),
            "raw" => assert_eq!(
                fixture_response(
                    meta("POST", "/v1/responses").to_string().as_bytes(),
                    BODY,
                    port,
                    3000
                )
                .unwrap()
                .status,
                307
            ),
            _ => assert_eq!(
                auth_response(&url, &url, KEY, 3000, true).unwrap().status,
                307
            ),
        }
        task.join().unwrap();
        assert_eq!(
            target.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
    for path in [
        "/v1/files/../content",
        "/v1/batches?limit=99",
        "//host/v1/responses",
        "/v1/organization/costs",
    ] {
        expect_error(
            fixture_response(meta_get(path).as_bytes(), b"", address.port(), 500),
            "invalid_transport_route",
        );
    }
    expect_error(
        admin_fixture_response("/v1/responses", address.port(), 500),
        "invalid_admin_route",
    );
    let url = format!("http://127.0.0.1:{}{AUTH_PATH}", address.port());
    expect_error(
        auth_response(&url, "https://other.invalid", KEY, 500, true),
        "invalid_auth_authority_pin",
    );
    expect_error(
        auth_response(&url, &url, KEY, 500, false),
        "invalid_auth_authority_scheme",
    );
    assert_eq!(
        target.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn authority_reads_preserve_headers_and_exact_body() {
    let cost = "/v1/organization/costs?bucket_width=1d&page=cursor%2B%3D";
    let raw = br#"{"amount":0.00000000000000000000000000000001}"#;
    let (port, task) = server(move |s| respond(s, 200, "application/json", raw, ""));
    let mut r = admin_fixture_response(cost, port, 3000).unwrap();
    let mut out = Vec::new();
    r.read_to_end(&mut out).unwrap();
    assert_eq!(out, raw);
    let call = task.join().unwrap();
    assert_eq!(call.path, cost);
    assert_eq!(call.headers["authorization"], "Bearer local-fixture-only");
    let (port, task) = server(|s| respond(s, 200, "application/json", b"{}", ""));
    let url = format!("http://127.0.0.1:{port}{AUTH_PATH}");
    let mut r = auth_response(&url, &url, KEY, 3000, true).unwrap();
    out.clear();
    r.read_to_end(&mut out).unwrap();
    assert_eq!(out, b"{}");
    let call = task.join().unwrap();
    assert_eq!(
        (call.method.as_str(), call.path.as_str()),
        ("GET", AUTH_PATH)
    );
    assert!(call.body.is_empty());
    assert_eq!(call.headers["cache-control"], "no-store");
    assert_eq!(call.headers["authorization"], format!("Bearer {KEY}"));
}
