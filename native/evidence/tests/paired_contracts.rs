use boiled_evidence_core::{common::sha, execute, paired, paired_fixture};
use serde_json::{json, Value};
use std::fs;
use tempfile::tempdir;
fn compare(path: &std::path::Path) -> Value {
    paired::compare(path, &sha(&fs::read(path).unwrap())).unwrap()
}
#[test]
fn fixture_is_reproducible_and_all_four_outcomes_are_observed() {
    let dir = tempdir().unwrap();
    let a = paired_fixture::create(&dir.path().join("first")).unwrap();
    let b = paired_fixture::create(&dir.path().join("second")).unwrap();
    assert_eq!(fs::read(&a).unwrap(), fs::read(&b).unwrap());
    let result = compare(&a);
    assert_eq!(result, compare(&b));
    assert_eq!(
        result["outcomes"],
        json!({"both":1,"agent_flow_only":1,"direct_only":1,"neither":1})
    );
    assert_eq!(result["direct"]["duration"]["p95"], 4.0);
    assert!(result["direct"]["reported_cost_usd"]["total"].is_null());
    assert_eq!(result["model_calls_by_comparator"], 0);
    assert!(paired_fixture::create(a.parent().unwrap())
        .unwrap_err()
        .contains("requires_new_directory"));
}
#[test]
fn pinned_output_tamper_and_forged_report_are_distinct() {
    let dir = tempdir().unwrap();
    let path = paired_fixture::create(&dir.path().join("fixture")).unwrap();
    let target = path
        .parent()
        .unwrap()
        .join("runs/alpha-1-agent_flow/answer.txt");
    fs::write(&target, b"MISS").unwrap();
    assert!(paired::compare(&path, &sha(&fs::read(&path).unwrap()))
        .unwrap_err()
        .contains("evidence_sha_drift"));
    let mut suite: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let rows = suite["trials"].as_array_mut().unwrap();
    let row = rows
        .iter_mut()
        .find(|r| r["case"] == "alpha" && r["repeat"] == 1 && r["arm"] == "agent_flow")
        .unwrap();
    row["output"]["sha256"] = json!(sha(b"MISS"));
    fs::write(&path, suite.to_string()).unwrap();
    let result = compare(&path);
    assert_eq!(result["local_qa_concordant"], false);
    assert_eq!(
        result["local_qa_disagreements"],
        json!([{"case":"alpha","repeat":1,"arm":"agent_flow"}])
    );
    assert_eq!(result["outcomes"]["direct_only"], 2);
}
fn v1_trial(case: &str, repeat: u64, arm: &str, digest: &str, missing: bool) -> Value {
    json!({"case":case,"repeat":repeat,"arm":arm,"report":{"path":"report.xml","sha256":digest,"format":"junit"},
        "usage":{"source":"operator_report","duration_seconds":1.2345,"model_calls":1000000000000000u64,
            "input_tokens":if missing{Value::Null}else{json!(1)},"output_tokens":2,"cost_usd":null}})
}
#[test]
fn exact_integer_totals_case_order_and_paired_missing_metrics() {
    let dir = tempdir().unwrap();
    let report = b"<testsuite><testcase name=\"ac\"/></testsuite>";
    fs::write(dir.path().join("report.xml"), report).unwrap();
    let digest = sha(report);
    let mut rows = vec![];
    for case in ["zeta", "alpha"] {
        for repeat in 1..=10 {
            for arm in paired::ARMS {
                rows.push(v1_trial(
                    case,
                    repeat,
                    arm,
                    &digest,
                    case == "zeta" && repeat == 1 && arm == "direct",
                ));
            }
        }
    }
    let raw = format!(
        r#"{{"version":"{}","cases":{{"zeta":["ac"],"alpha":["ac"]}},"repetitions":10,"trials":{}}}"#,
        paired::V1,
        json!(rows)
    );
    let path = dir.path().join("suite.json");
    fs::write(&path, raw).unwrap();
    let r = compare(&path);
    assert_eq!(r["comparable_pairs"], 20);
    assert_eq!(r["paired_cases"][0]["case"], "zeta");
    assert_eq!(
        r["direct"]["reported_model_calls"]["total"],
        json!(20_000_000_000_000_000u64)
    );
    assert_eq!(r["direct"]["reported_input_tokens"]["samples"], 19);
    assert!(r["agent_flow"]["reported_input_tokens"]["total"].is_null());
    assert!(r["direct"]["reported_cost_usd"]["total"].is_null());
    assert_eq!(r["direct"]["duration"]["p50"], 1.234);
}
#[test]
fn artifact_receipt_and_hardlink_fail_closed() {
    let dir = tempdir().unwrap();
    let run = dir.path().join("run");
    let root = run.join("artifacts");
    fs::create_dir_all(&root).unwrap();
    let target = root.join("proof.txt");
    fs::write(&target, b"proof").unwrap();
    let r = execute(json!({"op":"artifact_read","run":run,"relative":"proof.txt"})).unwrap();
    assert_eq!(
        r["receipt"],
        json!({"path":"proof.txt","size":5,"sha256":sha(b"proof")})
    );
    assert_eq!(r["raw_base64"], "cHJvb2Y=");
    fs::hard_link(&target, root.join("alias.txt")).unwrap();
    assert!(
        execute(json!({"op":"artifact_receipt","run":run,"relative":"alias.txt"}))
            .unwrap_err()
            .contains("unsafe_artifact")
    );
    for name in ["../proof.txt", ".env", "proof.txt:ads", "nested//proof.txt"] {
        assert!(execute(json!({"op":"artifact_receipt","run":run,"relative":name})).is_err());
    }
}
#[test]
fn artifact_json_snapshot_binds_bytes_and_rejects_stale_or_invalid_content() {
    let dir = tempdir().unwrap();
    let run = dir.path().join("run");
    let root = run.join("artifacts");
    fs::create_dir_all(&root).unwrap();
    let target = root.join("proof.json");
    let raw = b"{\"z\":1,\"a\":9007199254740993}\r\n";
    fs::write(&target, raw).unwrap();
    let expected = json!({"path":"proof.json","size":raw.len(),"sha256":sha(raw)});
    use boiled_evidence_core::artifact::read_owned;
    let result = read_owned(&run, "proof.json", Some(&expected), true).unwrap();
    assert_eq!(&result[..64], sha(raw).as_bytes());
    assert_eq!(&result[64..], raw);
    fs::write(&target, b"{\"z\":2}").unwrap();
    assert_eq!(
        read_owned(&run, "proof.json", Some(&expected), true).unwrap_err(),
        "artifact_receipt_drift"
    );
    let unpinned = || read_owned(&run, "proof.json", None, true);
    for (raw, reason) in [
        (b"{\"a\":1,\"a\":2}".as_slice(), "duplicate_json_field"),
        (b"{\"a\":1e400}".as_slice(), "nonfinite_json_number"),
        (b"[]".as_slice(), "json_must_be_object"),
    ] {
        fs::write(&target, raw).unwrap();
        assert_eq!(unpinned().unwrap_err(), reason);
    }
    fs::write(&target, vec![b' '; 2_000_001]).unwrap();
    assert_eq!(unpinned().unwrap_err(), "invalid_json_path");
    fs::write(&target, b"{}").unwrap();
    fs::hard_link(&target, root.join("alias.json")).unwrap();
    assert!(unpinned().unwrap_err().contains("unsafe_artifact"));
}
#[test]
fn index_never_overwrites_ordinary_file() {
    let dir = tempdir().unwrap();
    let doc = dir.path().join("guide.md");
    let content = b"# Original\nverification";
    fs::write(&doc, content).unwrap();
    let req = json!({"op":"rag_build","db":doc,"entries":[{"name":"guide","path":doc,"sha256":sha(content)}],"roots":[dir.path()]});
    assert!(execute(req)
        .unwrap_err()
        .contains("refuse_overwrite_non_index"));
    assert_eq!(fs::read(&doc).unwrap(), content);
}
