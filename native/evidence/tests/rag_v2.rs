use boiled_evidence_core::{common::sha, execute, retrieval, store};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn build(op: &str, db: &Path, root: &Path, entries: &[Value]) -> Result<Value, String> {
    execute(json!({"op":op,"db":db,"entries":entries,"roots":[root]}))
}
fn fixture(root: &Path, n: usize, sections: usize) -> Vec<Value> {
    fs::create_dir_all(root).unwrap();
    (0..n)
        .map(|i| {
            let dir = root.join(format!("skill-{i:05}"));
            fs::create_dir_all(dir.join("references")).unwrap();
            let path = dir.join("SKILL.md");
            let mut body = format!(
                "---\nname: storage-{i}\ndescription: transaction recovery\n---\n# Recovery\n"
            );
            for j in 0..sections {
                let line = match j % 4 {
                    0 => "Always verify transaction rollback before recovery.",
                    1 => "Run transaction rollback and preserve the snapshot. references/guide.md",
                    2 => "Do not omit constraints. 검증 café 😀",
                    _ => "Networking and graphics procedure.",
                };
                body.push_str(&format!("## Section {j}\n{line}\n"));
            }
            if i % 2 == 0 {
                body = body.replace('\n', "\r\n");
            }
            fs::write(&path, &body).unwrap();
            let reference = dir.join("references/guide.md");
            fs::write(&reference, "# Guide\nVerify the snapshot.\n").unwrap();
            json!({"name":format!("owner-{:03}",i%8),"path":path,"sha256":sha(body.as_bytes()),
            "references":if i%8==0 {vec![reference]}else{vec![]}})
        })
        .collect()
}
fn search(
    db: &Path,
    root: &Path,
    question: &str,
    owners: &[String],
    dimensions: &[String],
    budget: usize,
) -> Result<Value, String> {
    execute(
        json!({"op":"rag_search","db":db,"roots":[root],"question":question,
        "owners":owners,"dimensions":dimensions,"budget_bytes":budget}),
    )
}
fn compare_logical(a: &Path, b: &Path) {
    let conn = Connection::open(a).unwrap();
    conn.execute("ATTACH DATABASE ? AS v2", [b.to_string_lossy().as_ref()])
        .unwrap();
    for (table,columns) in [
        ("source_documents","*"),
        ("source_chunks","chunk_id,source_id,ordinal,heading_path_json,start_line,end_line,start_char,end_char,start_byte,end_byte,content_sha256,content,facets_json"),
        ("chunk_facets","*"),("chunk_relations","*"),("chunk_fts","*")
    ] {
        let sql=format!("SELECT (SELECT count(*) FROM (SELECT {columns} FROM main.{table} EXCEPT SELECT {columns} FROM v2.{table}))+(SELECT count(*) FROM (SELECT {columns} FROM v2.{table} EXCEPT SELECT {columns} FROM main.{table}))");
        assert_eq!(conn.query_row(&sql,[],|r|r.get::<_,i64>(0)).unwrap(),0,"{table}");
        let q=format!("SELECT (SELECT count(*) FROM main.{table})=(SELECT count(*) FROM v2.{table})");
        assert!(conn.query_row(&q,[],|r|r.get::<_,bool>(0)).unwrap(),"{table}");
    }
    assert_eq!(conn.query_row("SELECT count(*) FROM main.source_chunks a JOIN v2.source_chunks b ON a.chunk_id=b.chunk_id WHERE a.rowid<>b.chunk_row",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    let rows=conn.query_row("SELECT (SELECT count(*) FROM v2.source_chunks)=(SELECT count(*) FROM v2.chunk_projection)",[],|r|r.get::<_,bool>(0)).unwrap();
    assert!(rows);
}
fn query_cases(a: &Path, b: &Path, root: &Path) {
    let a_conn = store::open(a).unwrap();
    let b_conn = store::open(b).unwrap();
    for (query, owners, dimensions) in [
        ("verify transaction rollback recovery", vec![], vec![]),
        ("transaction", vec!["owner-001".to_owned()], vec![]),
        ("verify", vec![], vec!["constraint".to_owned()]),
        (
            "snapshot",
            vec!["owner-001".to_owned()],
            vec!["procedure".to_owned()],
        ),
        ("검증 café", vec![], vec![]),
        ("graphics unrelated", vec![], vec![]),
        ("notfound", vec![], vec![]),
    ] {
        let tokens = retrieval::terms(query, &[], &[]).unwrap();
        for limit in [1, 17, 256] {
            let legacy =
                retrieval::candidates(&a_conn, &tokens, &owners, &dimensions, limit).unwrap();
            let modern =
                retrieval::candidates(&b_conn, &tokens, &owners, &dimensions, limit).unwrap();
            assert_eq!(legacy, modern, "candidate fixture {query} {limit}");
        }
        for budget in [512, 16_000, 36_000] {
            assert_eq!(
                search(a, root, query, &owners, &dimensions, budget).unwrap(),
                search(b, root, query, &owners, &dimensions, budget).unwrap(),
                "{query} {budget}"
            );
        }
    }
}
#[test]
fn v2_real_sources_preserve_logical_rows_and_fixture_search() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let entries = fixture(&root, 40, 12);
    let a = d.path().join("v1.db");
    let b = d.path().join("v2.db");
    let mut old = build("rag_build", &a, &root, &entries).unwrap();
    let mut new = build("rag_build_v2", &b, &root, &entries).unwrap();
    old.as_object_mut().unwrap().remove("database");
    new.as_object_mut().unwrap().remove("database");
    assert_eq!(old, new);
    assert_eq!(store::info(&a).unwrap()["store_version"], store::VERSION);
    assert_eq!(store::info(&b).unwrap()["store_version"], store::VERSION_V2);
    compare_logical(&a, &b);
    query_cases(&a, &b, &root);
    assert_eq!(
        store::verify(&a, &[root.clone()]).unwrap(),
        store::verify(&b, &[root.clone()]).unwrap()
    );
    // Explicit INTEGER PRIMARY KEY is stable across VACUUM.
    let conn = Connection::open(&b).unwrap();
    conn.execute_batch("VACUUM").unwrap();
    drop(conn);
    compare_logical(&a, &b);
    query_cases(&a, &b, &root);
}

#[test]
fn version_and_schema_mismatch_fail_closed_without_overwrite() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let entries = fixture(&root, 2, 4);
    let a = d.path().join("v1.db");
    let b = d.path().join("v2.db");
    build("rag_build", &a, &root, &entries).unwrap();
    build("rag_build_v2", &b, &root, &entries).unwrap();
    let a_bytes = fs::read(&a).unwrap();
    let b_bytes = fs::read(&b).unwrap();
    assert!(build("rag_build_v2", &a, &root, &entries).is_err());
    assert!(build("rag_build", &b, &root, &entries).is_err());
    assert_eq!(fs::read(&a).unwrap(), a_bytes);
    assert_eq!(fs::read(&b).unwrap(), b_bytes);
    let mut wrong = entries.clone();
    wrong[0]["sha256"] = json!("0".repeat(64));
    assert!(build("rag_build_v2", &b, &root, &wrong)
        .unwrap_err()
        .contains("sha_drift"));
    assert_eq!(fs::read(&b).unwrap(), b_bytes);
    let plain = d.path().join("plain.txt");
    fs::write(&plain, b"do not overwrite").unwrap();
    assert!(build("rag_build_v2", &plain, &root, &entries).is_err());
    assert_eq!(fs::read(&plain).unwrap(), b"do not overwrite");
    for sql in [
        "UPDATE index_metadata SET value='agent-flow-skill-rag-store.v1' WHERE name='store_version'",
        "UPDATE index_metadata SET value='invalid' WHERE name='schema_sha256'",
        "UPDATE index_metadata SET value='invalid' WHERE name='chunk_version'",
        "DROP INDEX idx_chunk_source",
        "DROP TABLE chunk_projection",
        "CREATE TABLE unexpected(x)",
    ] {
        let tampered=d.path().join("tampered.db");
        fs::write(&tampered,&b_bytes).unwrap();
        let c=Connection::open(&tampered).unwrap();c.execute_batch(sql).unwrap();drop(c);
        let bytes=fs::read(&tampered).unwrap();
        assert!(store::open(&tampered).is_err(),"{sql}");
        assert!(search(&tampered,&root,"transaction",&[],&[],512).is_err(),"{sql}");
        assert!(build("rag_build_v2",&tampered,&root,&entries).is_err(),"{sql}");
        assert_eq!(fs::read(&tampered).unwrap(),bytes);
    }
    let owners = vec!["owner-000".to_owned()];
    let question = "verify transaction rollback recovery";
    assert!(
        search(&b, &root, question, &owners, &[], 36_000).unwrap()["selected_chunk_count"]
            .as_u64()
            .unwrap()
            > 0
    );
    let path = PathBuf::from(entries[0]["path"].as_str().unwrap());
    fs::write(&path, "modified transaction source").unwrap();
    assert!(store::verify(&b, &[root.clone()])
        .unwrap_err()
        .contains("sha_drift"));
    assert!(search(&b, &root, question, &owners, &[], 36_000)
        .unwrap_err()
        .contains("sha_drift"));
}

#[test]
fn v2_cli_build_search_info() {
    use std::process::Command;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    fs::create_dir_all(&root).unwrap();
    let source = root.join("SKILL.md");
    // The guard has no query token, so it cannot enter the FTS candidates.
    // Its addition is independent of path-derived chunk ID ordering.
    fs::write(&source, "## Constraints\nDo not omit prerequisites.\n## Verify transaction rollback procedure\nRun transaction rollback.\n").unwrap();
    let path = source.to_str().unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_boiled-evidence"))
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        value
    };
    let root = root.to_str().unwrap();
    for action in ["build", "build-v2"] {
        let db = d.path().join(format!("{action}.db"));
        let db = db.to_str().unwrap();
        run(&["rag", action, "--db", db, "--root", root, "--source", path]);
        let version = if action == "build" {
            store::VERSION
        } else {
            store::VERSION_V2
        };
        assert_eq!(run(&["rag", "info", "--db", db])["store_version"], version);
        let args = [
            "rag",
            "search",
            "--db",
            db,
            "--root",
            root,
            "--query",
            "verify transaction rollback",
        ];
        let brief = run(&args);
        assert!(brief["selected_chunk_count"].as_u64().unwrap() > 0);
        let guard = brief["hits"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["selection_reason"] == "same_source_guard")
            .expect("guard in brief result");
        assert_eq!(guard["matched_terms"], json!([]));
        let mut args = args.to_vec();
        args.push("--full-content");
        let full = run(&args);
        assert_eq!(brief["selected_chunk_count"], full["selected_chunk_count"]);
        assert!(full["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["selection_reason"] == "same_source_guard"
                && v.get("matched_terms").is_none()));
    }
}
