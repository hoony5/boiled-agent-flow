use boiled_evidence_core::{common::sha, execute};
use serde_json::{json, Value};
use std::fs;
use tempfile::tempdir;

fn run(op: &str, mut v: Value) -> Value {
    v["op"] = json!(op);
    execute(v).unwrap()
}
const DOC:&str="---\nname: StorageGuide\ndescription: >-\n  Transaction rollback and safe deployment.\n---\n# Recovery\nMeasure transaction failures.\n## Preconditions\nUse a snapshot before you deploy.\n## Procedure\nRun rollback and verify the transaction log.\n";
#[test]
fn markdown_is_byte_exact_including_crlf_and_unicode() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("guide.md");
    let content = format!("{}\n## 검증\n한국어 🚀 test\n", DOC).replace('\n', "\r\n");
    fs::write(&path, &content).unwrap();
    let parsed = run(
        "parse_markdown",
        json!({"path":path,"expected_sha":sha(content.as_bytes())}),
    );
    for c in parsed["chunks"].as_array().unwrap() {
        let a = c["start_byte"].as_u64().unwrap() as usize;
        let b = c["end_byte"].as_u64().unwrap() as usize;
        assert_eq!(&content[a..b], c["content"].as_str().unwrap());
        assert_eq!(sha(content.get(a..b).unwrap().as_bytes()), c["content_sha256"]);
    }
    assert_eq!(
        parsed["description"],
        "Transaction rollback and safe deployment."
    );
}
#[test]
fn index_is_atomic_and_source_verified() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("guide.md");
    let db = dir.path().join("index.sqlite3");
    fs::write(&path, DOC).unwrap();
    let entry = json!({"name":"storage","path":path,"sha256":sha(DOC.as_bytes())});
    let args = json!({"db":db,"entries":[entry],"roots":[dir.path()]});
    assert_eq!(run("rag_build", args.clone())["sources"], 1);
    let q = json!({"db":db,"question":"transaction rollback","roots":[dir.path()]});
    let found = run("rag_search", q.clone());
    assert!(found["selected_chunk_count"].as_u64().unwrap() > 0);
    let mut bad = args;
    bad["op"] = json!("rag_build");
    bad["entries"][0]["sha256"] = json!("0".repeat(64));
    assert!(execute(bad).unwrap_err().contains("sha_drift"));
    assert_eq!(
        run("rag_verify", json!({"db":db,"roots":[dir.path()]}))["sources"],
        1
    );
    fs::write(&path, format!("{DOC}changed")).unwrap();
    let mut q = q;
    q["op"] = json!("rag_search");
    assert!(execute(q).unwrap_err().contains("source_sha_drift"));
}
#[test]
fn root_and_budget_and_sql_filters() {
    let dir = tempdir().unwrap();
    let other = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let db = dir.path().join("index.sqlite3");
    fs::write(&path, DOC).unwrap();
    let entry = json!({"name":"storage","path":path});
    assert!(execute(
        json!({"op":"rag_build","db":db,"entries":[entry.clone()],"roots":[other.path()]})
    )
    .unwrap_err()
    .contains("outside_allowed_roots"));
    run("rag_build", json!({"db":db,"entries":[entry]}));
    let found = run(
        "rag_search",
        json!({"db":db,"question":"rollback\" OR DROP TABLE source_documents","budget_bytes":450}),
    );
    assert!(found["used_bytes"].as_u64().unwrap() <= 450);
    assert_eq!(run("rag_verify", json!({"db":db}))["sources"], 1);
}
#[test]
fn pinned_qa_and_hardlink_rejection() {
    let dir = tempdir().unwrap();
    let workspace = dir.path().join("worker");
    fs::create_dir(&workspace).unwrap();
    let output = workspace.join("result.txt");
    fs::write(&output, "verified text").unwrap();
    let rubric = dir.path().join("rubric.json");
    let raw=json!({"version":"benchmark-declarative-qa.v1","cases":{"case":[{"id":"ac","path":"result.txt","operator":"contains","expected":"verified"}]}}).to_string();
    fs::write(&rubric, &raw).unwrap();
    let args = json!({"workspace":workspace,"rubric_file":rubric,"rubric_sha":sha(raw.as_bytes()),"case_id":"case","required":["ac"]});
    let r = run("qa_declarative", args.clone());
    assert_eq!(r["passed"], 1);
    assert_eq!(r["independent_product_qa"], false);
    fs::hard_link(&output, workspace.join("mirror.txt")).unwrap();
    let mut args = args;
    args["op"] = json!("qa_declarative");
    assert!(execute(args).unwrap_err().contains("hardlink"));
}
#[test]
fn xml_skips_and_encoded_dtd_fail_closed() {
    let dir = tempdir().unwrap();
    let report = dir.path().join("report.xml");
    let raw =
        b"<testsuite><testcase name=\"a\"/><testcase name=\"b\"><skipped/></testcase></testsuite>";
    fs::write(&report, raw).unwrap();
    let mut request = json!({"report_file":report,"report_sha":sha(raw),"case_id":"case","required":["a","b"],"fmt":"junit"});
    let r = run("qa_report", request.clone());
    assert_eq!(r["passed"], 1);
    assert_eq!(r["failed"], 1);
    let dtd="<?xml version=\"1.0\" encoding=\"utf-16\"?><!DOCTYPE testsuite [<!ENTITY n \"a\">]><testsuite><testcase name=\"&n;\"/></testsuite>";
    let mut utf16 = vec![255, 254];
    utf16.extend(dtd.encode_utf16().flat_map(u16::to_le_bytes));
    fs::write(&report, &utf16).unwrap();
    request["report_sha"] = json!(sha(&utf16));
    request["op"] = json!("qa_report");
    assert!(execute(request)
        .unwrap_err()
        .contains("xml_external_entities_forbidden"));
}
#[test]
fn utf16_normal_report_is_supported() {
    let xml="<?xml version=\"1.0\" encoding=\"utf-16\"?><testsuite><testcase name=\"검증\"/></testsuite>";
    let mut raw = vec![255, 254];
    raw.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    let counts = boiled_evidence_core::reports::report_counts(&raw, "junit").unwrap();
    assert_eq!(counts["executed"], 1);
    assert_eq!(counts["passed"], 1);
}
#[test]
fn malformed_xml_is_not_evidence() {
    for raw in [
        "<testsuite><testcase name=\"a\"/></testsuite><testsuite/>",
        "<testsuite><testcase name=\"&unknown;\"/></testsuite>",
        "<testsuite><testcase name=\"a\"></testsuite>",
    ] {
        assert!(boiled_evidence_core::reports::report_counts(raw.as_bytes(), "junit").is_err());
    }
}
