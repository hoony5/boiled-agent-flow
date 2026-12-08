use boiled_evidence_core::{common::sha, retrieval, store};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn run(args: &[&str], input: Option<&[u8]>, expected: i32) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_boiled-evidence"));
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().unwrap();
    if let Some(raw) = input {
        child.stdin.take().unwrap().write_all(raw).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(expected),
        "{} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn path(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn native_qa_commands_use_pinned_files_and_exact_ids() {
    let d = tempfile::tempdir().unwrap();
    let report = d.path().join("report.xml");
    let raw =
        b"<testsuite><testcase name=\"a\"/><testcase name=\"b\"><skipped/></testcase></testsuite>";
    fs::write(&report, raw).unwrap();
    let counts = run(
        &[
            "qa",
            "counts",
            "--report",
            path(&report),
            "--format",
            "junit",
        ],
        None,
        0,
    );
    assert_eq!(
        counts,
        json!({"passed":1,"failed":0,"skipped":1,"executed":1})
    );
    let digest = sha(raw);
    let args = [
        "qa",
        "report",
        "--report",
        path(&report),
        "--sha256",
        &digest,
        "--format",
        "junit",
        "--case",
        "case",
        "--required",
        "a",
        "--required",
        "b",
    ];
    let result = run(&args, None, 0);
    assert_eq!(result["passed"], 1);
    assert_eq!(result["failed"], 1);
    assert_eq!(result["independent_product_qa"], false);
    assert_eq!(result["tests_executed_by_importer"], false);
    let request = json!({"op":"qa_report","report_file":report,"report_sha":digest,
        "case_id":"case","required":["a","b"],"fmt":"junit"})
    .to_string();
    assert_eq!(run(&[], Some(request.as_bytes()), 0)["result"], result);
    let mut wrong_id = args;
    wrong_id[13] = "c";
    assert_eq!(
        run(&wrong_id, None, 2)["reason"],
        "qa_report_test_identity_mismatch"
    );
    fs::write(&report, b"<testsuite><testcase name=\"a\"/></testsuite>").unwrap();
    assert_eq!(run(&args, None, 2)["reason"], "qa_test_report_hash_drift");

    let workspace = d.path().join("worker");
    fs::create_dir(&workspace).unwrap();
    fs::write(workspace.join("out.txt"), b"verified").unwrap();
    let rubric = d.path().join("rubric.json");
    let spec = json!({"version":"benchmark-declarative-qa.v1","cases":{"case":[
        {"id":"ac","path":"out.txt","operator":"exact_text","expected":"verified"}]}})
    .to_string();
    fs::write(&rubric, &spec).unwrap();
    let pin = sha(spec.as_bytes());
    let args = [
        "qa",
        "declarative",
        "--workspace",
        path(&workspace),
        "--rubric",
        path(&rubric),
        "--sha256",
        &pin,
        "--case",
        "case",
        "--required",
        "ac",
    ];
    let result = run(&args, None, 0);
    assert_eq!(result["passed"], 1);
    assert_eq!(result["failed"], 0);
    assert_eq!(result["independent_product_qa"], false);
    fs::write(workspace.join("out.txt"), b"not verified").unwrap();
    assert_eq!(run(&args, None, 0)["failed"], 1);
}

#[test]
fn artifact_command_exports_one_pinned_snapshot_without_overwrite() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("run");
    let artifacts = root.join("artifacts");
    fs::create_dir_all(&artifacts).unwrap();
    let raw: Vec<u8> = (0..=255).collect();
    fs::write(artifacts.join("payload.bin"), &raw).unwrap();
    let out = d.path().join("export.bin");
    let pin = sha(&raw);
    let args = [
        "artifact",
        "--run",
        path(&root),
        "--relative",
        "payload.bin",
        "--sha256",
        &pin,
        "--out",
        path(&out),
    ];
    let receipt = run(&args, None, 0);
    assert_eq!(
        receipt,
        json!({"path":"payload.bin","size":raw.len(),"sha256":pin})
    );
    assert_eq!(fs::read(&out).unwrap(), raw);
    assert_eq!(run(&args[..7], None, 0), receipt);
    run(&args, None, 2);
    assert_eq!(fs::read(&out).unwrap(), raw);
    let missing = d.path().join("not-created.bin");
    let mut drift = args;
    let wrong_pin = "0".repeat(64);
    drift[6] = &wrong_pin;
    drift[8] = path(&missing);
    assert_eq!(run(&drift, None, 2)["reason"], "artifact_receipt_drift");
    assert!(!missing.exists());
    let mut unsafe_path = args;
    unsafe_path[4] = "../payload.bin";
    unsafe_path[8] = path(&missing);
    assert_eq!(run(&unsafe_path, None, 2)["reason"], "unsafe_artifact_path");
    assert!(!missing.exists());
}

#[test]
fn native_rag_build_search_verify_and_info() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("knowledge");
    fs::create_dir(&root).unwrap();
    let source = root.join("guide.md");
    fs::write(&source,"# Transaction rollback\n## Preconditions\nAlways verify the database snapshot before transaction rollback.\n## Procedure\nRun transaction rollback and verify the log.\n").unwrap();
    let db = d.path().join("index.sqlite3");
    let build = run(
        &[
            "rag",
            "build",
            "--db",
            path(&db),
            "--source",
            path(&source),
            "--root",
            path(&root),
        ],
        None,
        0,
    );
    assert_eq!(build["sources"], 1);
    let search = run(
        &[
            "rag",
            "search",
            "--db",
            path(&db),
            "--query",
            "transaction rollback",
            "--root",
            path(&root),
        ],
        None,
        0,
    );
    let hits = search["hits"].as_array().unwrap();
    assert!(!hits.is_empty());
    assert!(hits[0]["preview"].is_string());
    assert!(hits[0].get("content").is_none());
    let full = run(
        &[
            "rag",
            "search",
            "--db",
            path(&db),
            "--query",
            "transaction rollback",
            "--root",
            path(&root),
            "--full-content",
        ],
        None,
        0,
    );
    for hit in full["hits"].as_array().unwrap() {
        assert_eq!(retrieval::verify_chunk(hit, &[root.clone()]).unwrap(), *hit);
    }
    let info = run(&["rag", "info", "--db", path(&db)], None, 0);
    assert_eq!(info["store_version"], "agent-flow-skill-rag-store.v1");
    assert_eq!(
        run(
            &["rag", "verify", "--db", path(&db), "--root", path(&root)],
            None,
            0
        )["sources"],
        1
    );
    fs::write(&source, "# changed").unwrap();
    assert_eq!(
        run(
            &["rag", "verify", "--db", path(&db), "--root", path(&root)],
            None,
            2
        )["status"],
        "blocked"
    );
}

#[test]
fn paired_cli_keeps_pins_and_exclusive_output() {
    let d = tempfile::tempdir().unwrap();
    let folder = d.path().join("fixture");
    let result = run(&["fixture", "--out", path(&folder)], None, 0);
    assert_eq!(result["result"]["status"], "complete_pairs");
    let suite = folder.join("suite.json");
    let digest = sha(&fs::read(&suite).unwrap());
    let report = d.path().join("report.json");
    let args = [
        "compare",
        "--suite",
        path(&suite),
        "--suite-sha256",
        &digest,
        "--out",
        path(&report),
    ];
    let value = run(&args, None, 0);
    assert_eq!(value, result["result"]);
    let before = fs::read(&report).unwrap();
    run(&args, None, 2);
    assert_eq!(fs::read(&report).unwrap(), before);
    run(&["fixture", "--out", path(&folder)], None, 2);
    run(
        &[
            "compare",
            "--suite",
            path(&suite),
            "--suite-sha256",
            &"0".repeat(64),
        ],
        None,
        2,
    );
    let request =
        json!({"op":"paired_compare","suite_file":suite,"suite_sha256":digest}).to_string();
    assert_eq!(run(&[], Some(request.as_bytes()), 0)["result"], value);
}

#[test]
fn custom_native_candidates_preserve_budget_and_source_evidence() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("docs");
    fs::create_dir(&root).unwrap();
    let mut entries = Vec::new();
    for i in 0..6 {
        let p = root.join(format!("{i}.md"));
        fs::write(&p,"# transaction rollback\n## Preconditions\nAlways snapshot before rollback.\n## Procedure\nRun transaction rollback and verify the log.\n").unwrap();
        entries.push(store::Entry {
            name: format!("owner{i}"),
            path: p,
            sha256: None,
            references: vec![],
            skipped_references: 0,
        });
    }
    let db = d.path().join("index.sqlite3");
    store::rebuild(&db, entries, &[root.clone()]).unwrap();
    let conn = store::open(&db).unwrap();
    let tokens = retrieval::terms("transaction rollback", &[], &[]).unwrap();
    assert!(retrieval::candidates(&conn, &[], &[], &[], 256)
        .unwrap()
        .is_empty());
    assert_eq!(
        retrieval::candidates(&conn, &tokens, &[], &[], 1)
            .unwrap()
            .len(),
        1
    );
    assert!(retrieval::candidates(&conn, &tokens, &[], &[], 2001).is_err());
    let mut candidates = retrieval::candidates(&conn, &tokens, &[], &[], 256).unwrap();
    for hit in &mut candidates {
        hit["retrieval_score"] = json!(100);
    }
    let context = retrieval::assemble(&conn, candidates, 20_000, &[root]).unwrap();
    let owners: std::collections::BTreeSet<_> = context
        .hits
        .iter()
        .map(|h| h["skill_name"].as_str().unwrap())
        .collect();
    assert!(owners.len() > 3);
    assert!(context.used <= 20_000);
}
