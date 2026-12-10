//! Real guarded source-file v1/v2 scale comparison. No provider calls.
use boiled_evidence_core::{common::sha, store};
use rusqlite::{types::ValueRef, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::Instant,
};

fn call(exe: &Path, request: &Value) -> (Value, f64) {
    let raw = request.to_string();
    let start = Instant::now();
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
        .write_all(raw.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["ok"], true, "{value}");
    (value["result"].clone(), ms)
}
fn reject_old(exe: &Path, db: &Path) {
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
        .write_all(json!({"op":"rag_info","db":db}).to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["ok"], false, "old reader accepted v2: {value}");
    assert_eq!(value["error"], "skill_rag_index_version_mismatch");
}
fn stats(mut samples: Vec<f64>) -> Value {
    samples.sort_by(f64::total_cmp);
    json!({"p50_ms":samples[samples.len()/2],"p95_ms":samples[(samples.len()*95).div_ceil(100)-1],"samples_ms":samples})
}
fn build_request(op: &str, db: &Path, root: &Path, entries: &[Value]) -> Value {
    json!({"op":op,"db":db,"roots":[root],"entries":entries})
}
fn fixture(root: &Path, n: usize, sections: usize) -> (Vec<Value>, usize) {
    std::fs::create_dir_all(root).unwrap();
    let mut bytes = 0;
    let entries = (0..n)
        .map(|i| {
            let dir = root.join(format!("skill-{i:05}"));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("SKILL.md");
            let mut text =
                format!("---\nname: source-{i:05}\ndescription: recovery evidence\n---\n");
            for j in 0..sections {
                let body = if j % 97 == 0 {
                    "Raretoken graphics verify snapshot."
                } else if j % 13 == 0 {
                    "Do not omit the transaction constraint."
                } else if j % 7 == 0 {
                    "Run transaction rollback. 검증."
                } else {
                    "Verify transaction rollback evidence."
                };
                let heading = if j % 97 == 0 {
                    "Raretoken graphics"
                } else {
                    "Section"
                };
                text.push_str(&format!("## {heading} S{j}\n{body}\n"));
            }
            assert!(text.len() <= 96_000);
            bytes += text.len();
            std::fs::write(&path, &text).unwrap();
            json!({"name":format!("owner-{:03}",i%128),"path":path,"sha256":sha(text.as_bytes())})
        })
        .collect();
    (entries, bytes)
}
fn digest_rows(conn: &Connection, query: &str) -> Value {
    let mut stmt = conn.prepare(query).unwrap();
    let columns = stmt.column_count();
    let mut rows = stmt.query([]).unwrap();
    let mut hash = Sha256::new();
    let mut count = 0u64;
    fn cell(hash: &mut Sha256, tag: u8, bytes: &[u8]) {
        hash.update([tag]);
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    while let Some(row) = rows.next().unwrap() {
        for i in 0..columns {
            match row.get_ref(i).unwrap() {
                ValueRef::Null => cell(&mut hash, 0, &[]),
                ValueRef::Integer(n) => cell(&mut hash, 1, &n.to_le_bytes()),
                ValueRef::Real(n) => cell(&mut hash, 2, &n.to_bits().to_le_bytes()),
                ValueRef::Text(bytes) => cell(&mut hash, 3, bytes),
                ValueRef::Blob(bytes) => cell(&mut hash, 4, bytes),
            }
        }
        count += 1;
    }
    json!({"rows":count,"sha256":format!("{:x}",hash.finalize())})
}
fn logical(db: &Path, v2: bool) -> Value {
    let conn = store::open(db).unwrap();
    let chunk_row = if v2 { "chunk_row" } else { "rowid" };
    let mut result = serde_json::Map::new();
    let chunks=format!("SELECT {chunk_row},chunk_id,source_id,ordinal,heading_path_json,start_line,end_line,start_char,end_char,start_byte,end_byte,content_sha256,content,facets_json FROM source_chunks ORDER BY {chunk_row}");
    for (name,q) in [
        ("source_documents","SELECT * FROM source_documents ORDER BY id"),
        ("source_chunks",chunks.as_str()),
        ("chunk_facets","SELECT * FROM chunk_facets ORDER BY rowid"),
        ("chunk_relations","SELECT * FROM chunk_relations ORDER BY rowid"),
        ("chunk_fts","SELECT rowid,* FROM chunk_fts ORDER BY rowid"),
        ("shared_metadata","SELECT name,value FROM index_metadata WHERE name NOT IN ('store_version','schema_sha256') ORDER BY name")
    ]{
        result.insert(name.into(),digest_rows(&conn,q));
    }
    Value::Object(result)
}
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    assert_eq!(
        args.len(),
        3,
        "usage: rag_v2_scale OLD_EXE NEW_EXE SOURCE_COUNT"
    );
    let old = Path::new(&args[0]);
    let new = Path::new(&args[1]);
    let n: usize = args[2].to_str().unwrap().parse().unwrap();
    assert!((1..=1000).contains(&n));
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let sections = 1000;
    let (entries, source_bytes) = fixture(&root, n, sections);
    let paths = [d.path().join("v1.db"), d.path().join("v2.db")];
    // Single observed build per arm at each scale; no p50 claim.
    let mut builds = [0.0; 2];
    let (mut a, ms) = call(new, &build_request("rag_build", &paths[0], &root, &entries));
    builds[0] = ms;
    eprintln!("v1 built: {} chunks, {ms:.2} ms", a["chunks"]);
    let (mut b, ms) = call(
        new,
        &build_request("rag_build_v2", &paths[1], &root, &entries),
    );
    builds[1] = ms;
    eprintln!("v2 built: {} chunks, {ms:.2} ms", b["chunks"]);
    a.as_object_mut().unwrap().remove("database");
    b.as_object_mut().unwrap().remove("database");
    assert_eq!(a, b);
    assert_eq!(a["chunks"], n * sections);
    reject_old(old, &paths[1]);
    let t = Instant::now();
    let v1 = logical(&paths[0], false);
    let v2 = logical(&paths[1], true);
    assert_eq!(v1, v2);
    let digest_ms = t.elapsed().as_secs_f64() * 1000.0;
    let mut verification_ms = [0.0; 2];
    for arm in 0..2 {
        let (receipt, ms) = call(
            new,
            &json!({"op":"rag_verify","db":paths[arm],"roots":[root]}),
        );
        assert_eq!(receipt["sources"], n);
        verification_ms[arm] = ms;
    }
    eprintln!("logical digests and source verify matched");
    let mut queries = Vec::new();
    let pairs = if n <= 100 { 7 } else { 3 };
    for (name, question, owners, dims) in [
        (
            "broad",
            "verify transaction rollback recovery evidence",
            vec![],
            vec![],
        ),
        (
            "owner_filtered",
            "transaction recovery evidence",
            vec!["owner-001"],
            vec![],
        ),
        (
            "both",
            "rollback recovery evidence",
            vec!["owner-001"],
            vec!["procedure"],
        ),
        ("rare", "raretoken graphics", vec![], vec![]),
    ] {
        let request = |arm| {
            json!({"op":"rag_search","db":paths[arm],"roots":[root],"question":question,
            "owners":owners,"dimensions":dims,"budget_bytes":16000})
        };
        let mut samples = [vec![], vec![]];
        let mut expected = [None, None];
        for i in 0..pairs + 1 {
            for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                let (result, ms) = call(new, &request(arm));
                if let Some(value) = &expected[arm] {
                    assert_eq!(&result, value);
                } else {
                    expected[arm] = Some(result);
                }
                if i >= 1 {
                    samples[arm].push(ms);
                }
            }
        }
        let [before, after] = samples;
        let [v1_result, v2_result] = expected.map(Option::unwrap);
        let equal = v1_result == v2_result;
        // v2 intentionally has an explicit tie contract; retain a receipt
        // of any legacy implicit tie difference rather than hide it.
        queries.push(json!({"query":name,"v1":stats(before),"v2":stats(after),"complete_response_equal":equal,
            "v1_candidates":v1_result["candidate_count"],"v2_candidates":v2_result["candidate_count"],
            "v1_selected":v1_result["selected_chunk_count"],"v2_selected":v2_result["selected_chunk_count"]}));
        eprintln!("query {name}, complete equality={equal}");
    }
    println!("{}",serde_json::to_string_pretty(&json!({
        "kind":"real_guarded_file_rag_v2_scale","sources":n,"sections_per_source":sections,"chunks":n*sections,
        "source_bytes":source_bytes,"build_receipt":a,"build_observations_per_format":1,"build_ms":builds,
        "index_bytes":paths.each_ref().map(|p|p.metadata().unwrap().len()),
        "logical_digests":v1,"logical_digest_check_ms":digest_ms,"verification_ms":verification_ms,
        "old_reader_rejected_v2":true,"pairs":pairs,"warmups":1,"queries":queries,
        "old_sha256":sha(&std::fs::read(old).unwrap()),"new_sha256":sha(&std::fs::read(new).unwrap()),
        "scope":"real temporary generated Markdown files, guarded ingest and verify, fresh v1/v2 databases; no external production data or model calls"
    })).unwrap());
}
