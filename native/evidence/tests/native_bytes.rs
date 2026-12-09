use boiled_evidence_core::{
    common::sha, evidence_buffer_free, evidence_owned_read, sse, worker_observation,
};
use serde_json::{json, Value};
use std::fs;

fn abi_read(req: Value) -> Vec<u8> {
    let data = req.to_string();
    abi_read_raw(data.as_bytes())
}
fn abi_read_raw(data: &[u8]) -> Vec<u8> {
    let mut len = 0usize;
    let ptr = unsafe { evidence_owned_read(data.as_ptr(), data.len(), &mut len) };
    assert!(!ptr.is_null());
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
    unsafe { evidence_buffer_free(ptr, len) };
    bytes
}
#[test]
fn direct_abi_rejects_duplicate_request_fields() {
    use std::ffi::CStr;
    let bytes = abi_read_raw(br#"{"path":"invalid","path":"other","maximum":1}"#);
    assert_eq!(bytes, b"\x01invalid_read_request");
    let raw = br#"{"op":"invalid","op":"invalid"}"#;
    let ptr = unsafe { boiled_evidence_core::evidence_lock_request(raw.as_ptr(), raw.len()) };
    assert!(!ptr.is_null());
    let value: Value = serde_json::from_slice(unsafe { CStr::from_ptr(ptr).to_bytes() }).unwrap();
    unsafe { boiled_evidence_core::evidence_free(ptr) };
    assert_eq!(value, json!({"ok":false,"error":"invalid_lock_request"}));
}
#[test]
fn binary_snapshot_abi_has_exact_status_digest_and_payload() {
    let d = tempfile::tempdir().unwrap();
    let run = d.path().join("run");
    let artifacts = run.join("artifacts");
    fs::create_dir_all(&artifacts).unwrap();
    let file = artifacts.join("payload");
    let raw: Vec<_> = (0..2_000_000).map(|i| i as u8).collect();
    fs::write(&file, &raw).unwrap();
    let bytes = abi_read(json!({"run":run,"relative":"payload"}));
    assert_eq!(bytes[0], 0);
    assert_eq!(&bytes[1..65], sha(&raw).as_bytes());
    assert_eq!(&bytes[65..], raw);
    let bytes = abi_read(json!({"path":file,"maximum":2_000_000}));
    assert_eq!(bytes[0], 0);
    assert_eq!(&bytes[1..], raw);
    let error = abi_read(json!({"run":run,"relative":"payload","strict_json":true}));
    assert_eq!(error[0], 1);
    assert_eq!(
        abi_read(json!({"run":run,"relative":"payload","path":file}))[0],
        1
    );
    fs::write(&file, b"").unwrap();
    assert_eq!(abi_read(json!({"run":run,"relative":"payload"})).len(), 65);
}

#[test]
fn incremental_frames_stop_at_done_and_propagate_source_failure() {
    struct Source {
        lines: Vec<Vec<u8>>,
        i: usize,
    }
    impl sse::LineSource for Source {
        fn line(&mut self) -> Result<Option<&[u8]>, String> {
            let i = self.i;
            self.i += 1;
            self.lines
                .get(i)
                .map(|x| Some(x.as_slice()))
                .ok_or("fixture_read_failure".into())
        }
    }
    let mut s = Source {
        lines: vec![
            b"data: {\"type\":\"response.created\"}\n".to_vec(),
            b"\n".to_vec(),
            b"data: [DONE]\n".to_vec(),
            b"\n".to_vec(),
        ],
        i: 0,
    };
    let mut frames = sse::Frames::default();
    assert_eq!(
        frames.next(&mut s).unwrap().unwrap()["type"],
        "response.created"
    );
    assert!(frames.next(&mut s).unwrap().is_none());
    assert!(frames.next(&mut s).unwrap().is_none());
    assert_eq!(s.i, 4);
    let mut s = Source {
        lines: vec![b"data: {".to_vec()],
        i: 0,
    };
    assert_eq!(
        sse::consume(&mut s, || Ok(0.0)).unwrap_err(),
        "fixture_read_failure"
    );
}

#[test]
fn frame_limits_apply_across_physical_lines_and_raw_log_has_no_json_copy() {
    let raw = [
        b"data: ".as_slice(),
        &vec![b'x'; 5_000_000],
        b"\ndata: ",
        &vec![b'x'; 5_000_000],
        b"\n\n",
    ]
    .concat();
    let err = sse::Frames::default()
        .next(&mut sse::Lines::new(&raw))
        .unwrap_err();
    assert_eq!(err, "responses_sse_frame_limit");
    let raw = [
        br#"{"type":"item.completed","item":{"text":""#.as_slice(),
        &vec![b'x'; 2_000_000],
        b"\"}}\n",
    ]
    .concat();
    let value = worker_observation::diagnose(&raw);
    assert_eq!(value["worker_log_sha256_at_exit"], sha(&raw));
    assert_eq!(value["provider_tool_error_count"], 0);
    assert_eq!(value["usage"]["observed"], false);
}
