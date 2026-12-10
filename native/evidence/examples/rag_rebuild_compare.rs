//! Paired rebuild CLI measurement; compare all logical index tables.
use boiled_evidence_core::{common::sha, store};
use serde_json::{json, Value};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};
fn call(exe: &Path, request: &Value) -> (Value, f64) {
    let t = Instant::now();
    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let elapsed = t.elapsed().as_secs_f64() * 1000.0;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["ok"], true, "{value}");
    (value, elapsed)
}
fn stats(mut v: Vec<f64>) -> Value {
    v.sort_by(f64::total_cmp);
    json!({"p50_ms":v[v.len()/2],"p95_ms":v[(v.len()*95).div_ceil(100)-1],"samples_ms":v})
}
fn logical(db: &Path) -> Value {
    use rusqlite::types::ValueRef;
    use sha2::{Digest, Sha256};
    let conn = store::open(db).unwrap();
    let mut tables = serde_json::Map::new();
    for (table, order) in [
        ("source_documents", "id"),
        ("source_chunks", "chunk_id"),
        ("chunk_facets", "chunk_id,dimension"),
        (
            "chunk_relations",
            "from_chunk,relation,target_chunk,target_path,basis",
        ),
        ("chunk_fts", "rowid"),
        ("index_metadata", "name"),
    ] {
        let mut s = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY {order}"))
            .unwrap();
        let columns = s.column_count();
        let mut rows = s.query([]).unwrap();
        let mut hash = Sha256::new();
        let mut count = 0;
        while let Some(row) = rows.next().unwrap() {
            for i in 0..columns {
                let cell = row.get_ref(i).unwrap();
                let (tag, bytes): (u8, Vec<u8>) = match cell {
                    ValueRef::Null => (0, vec![]),
                    ValueRef::Integer(n) => (1, n.to_le_bytes().to_vec()),
                    ValueRef::Real(n) => (2, n.to_bits().to_le_bytes().to_vec()),
                    ValueRef::Text(s) => (3, s.to_vec()),
                    ValueRef::Blob(s) => (4, s.to_vec()),
                };
                hash.update([tag]);
                hash.update((bytes.len() as u64).to_le_bytes());
                hash.update(bytes);
            }
            count += 1;
        }
        tables.insert(
            table.into(),
            json!({"rows":count,"sha256":format!("{:x}",hash.finalize())}),
        );
    }
    if conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='chunk_projection')",
            [],
            |r| r.get::<_, bool>(0),
        )
        .unwrap()
    {
        let mut stmt = conn
            .prepare("SELECT rowid,heading,facets FROM chunk_projection ORDER BY rowid")
            .unwrap();
        let mut rows = stmt.query([]).unwrap();
        let mut hash = Sha256::new();
        let mut count = 0;
        while let Some(row) = rows.next().unwrap() {
            let id: i64 = row.get(0).unwrap();
            hash.update(id.to_le_bytes());
            for i in [1, 2] {
                let text: String = row.get(i).unwrap();
                hash.update((text.len() as u64).to_le_bytes());
                hash.update(text.as_bytes());
            }
            count += 1;
        }
        tables.insert(
            "chunk_projection".into(),
            json!({"rows":count,"sha256":format!("{:x}",hash.finalize())}),
        );
    }
    Value::Object(tables)
}
fn fixture(root: &Path, n: usize, sections: usize) -> (Vec<Value>, Vec<PathBuf>) {
    std::fs::create_dir_all(root).unwrap();
    let mut entries = Vec::new();
    let mut paths = Vec::new();
    for i in 0..n {
        let dir = root.join(format!("source-{i:05}"));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("SKILL.md");
        let mut text=format!("---\nname: skill-{i:05}\ndescription: transaction recovery\n---\n# Transaction rollback\n");
        for j in 0..sections {
            let body=match j%4 {
                0=>"Always verify transaction rollback and check the snapshot before recovery. Preserve evidence.\n",
                1=>"절차: 반드시 입력을 확인하고 복구 결과를 검증한다. references/guide.md\r\n",
                2=>"Do not omit the precondition. Test the command and verify output.\n",
                _=>"General narrative without a matching heading keyword. café Ελληνικά 😀\n",
            };
            text.push_str(&format!("## Procedure {j}\n{body}"));
        }
        std::fs::write(&path, text).unwrap();
        let refs = if i % 8 == 0 {
            std::fs::create_dir(dir.join("references")).unwrap();
            let p = dir.join("references/guide.md");
            std::fs::write(&p, "# Reference\nVerify transaction and snapshot.\n").unwrap();
            vec![p]
        } else {
            vec![]
        };
        entries.push(json!({"name":format!("owner-{i:05}"),"path":path,"references":refs}));
        paths.push(path);
    }
    (entries, paths)
}
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    assert!(args.len() == 2 || args.len() == 3);
    let v2 = args.get(2).is_some_and(|s| s == "v2");
    let op = if v2 { "rag_build_v2" } else { "rag_build" };
    let exes = [Path::new(&args[0]), Path::new(&args[1])];
    let d = tempfile::tempdir().unwrap();
    let mut cases = Vec::new();
    for (n, sections, repeats) in [(160, 12, 7), (1000, 20, 3)] {
        let root = d.path().join(format!("corpus-{n}"));
        let (entries, paths) = fixture(&root, n, sections);
        let db = d.path().join(format!("index-{n}.sqlite3"));
        let request = json!({"op":op,"db":db,"roots":[root],"entries":entries});
        let mut times = [vec![], vec![]];
        let (expected, _) = call(exes[0], &request);
        let expected_logical = logical(&db);
        for i in 0..repeats + 1 {
            for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                let (actual, ms) = call(exes[arm], &request);
                assert_eq!(actual, expected);
                assert_eq!(logical(&db), expected_logical);
                if i >= 1 {
                    times[arm].push(ms);
                }
            }
        }
        let size = db.metadata().unwrap().len();
        // Change a single source. Compare the full atomic rebuilds, not
        // an invented incremental API or an unverified prior-index cache.
        let path = &paths[0];
        let mut body = std::fs::read_to_string(path).unwrap();
        body.push_str("\n## Additional constraint\nDo not discard the verified snapshot.\n");
        std::fs::write(path, body).unwrap();
        let mut changed = [vec![], vec![]];
        let (changed_expected, _) = call(exes[0], &request);
        let changed_logical = logical(&db);
        for i in 0..3 {
            for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                let (actual, ms) = call(exes[arm], &request);
                assert_eq!(actual, changed_expected);
                assert_eq!(logical(&db), changed_logical);
                changed[arm].push(ms);
            }
        }
        let [before, after] = times;
        let [changed_before, changed_after] = changed;
        cases.push(json!({"sources":n,"sections_per_source":sections,"index_bytes":size,
            "logical":expected_logical,"changed_logical":changed_logical,
            "rebuild":{"before":stats(before),"after":stats(after),"pairs":repeats},
            "single_source_changed_then_full_rebuild":{"before":stats(changed_before),"after":stats(changed_after),"pairs":3}}));
        eprintln!("completed rebuild fixture {n}");
    }
    println!("{}",serde_json::to_string_pretty(&json!({"kind":"native_rag_rebuild_comparison","format":if v2 {"v2"}else{"v1"},"warmups":1,
        "baseline_sha256":sha(&std::fs::read(exes[0]).unwrap()),"candidate_sha256":sha(&std::fs::read(exes[1]).unwrap()),"cases":cases})).unwrap());
}
