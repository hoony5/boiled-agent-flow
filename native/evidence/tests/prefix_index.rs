use boiled_evidence_core::{common::sha, execute, store};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

fn entries(root: &Path, n: usize, sections: usize) -> Vec<Value> {
    fs::create_dir_all(root).unwrap();
    (0..n)
        .map(|i| {
            let path = root.join(format!("source-{i:05}.md"));
            let mut text =
                format!("---\nname: storage-{i}\ndescription: recovery\n---\n# Transaction\n");
            for j in 0..sections {
                let body = match j % 4 {
                    0 => "Verify transaction rollback and preserve recovery evidence.",
                    1 => "Run transaction rollback. Check snapshot integrity.",
                    2 => "Do not omit prerequisites. 검증 café.",
                    _ => "General graphics and network procedure.",
                };
                text.push_str(&format!("## Section {j}\n{body}\n"));
            }
            fs::write(&path, &text).unwrap();
            json!({"name":format!("owner-{:03}",i%16),"path":path,"sha256":sha(text.as_bytes())})
        })
        .collect()
}
fn manifest(v: &[Value]) -> Vec<store::Entry> {
    serde_json::from_value(json!(v)).unwrap()
}
fn same(a: &Path, b: &Path) {
    let conn = Connection::open(a).unwrap();
    conn.execute(
        "ATTACH DATABASE ? AS reference",
        [b.to_string_lossy().as_ref()],
    )
    .unwrap();
    for table in [
        "source_documents",
        "source_chunks",
        "chunk_facets",
        "chunk_relations",
        "chunk_projection",
        "chunk_fts",
        "index_metadata",
    ] {
        let q=format!("SELECT (SELECT count(*) FROM (SELECT * FROM main.{table} EXCEPT SELECT * FROM reference.{table}))+(SELECT count(*) FROM (SELECT * FROM reference.{table} EXCEPT SELECT * FROM main.{table}))");
        assert_eq!(
            conn.query_row(&q, [], |r| r.get::<_, i64>(0)).unwrap(),
            0,
            "{table}"
        );
        let q = format!(
            "SELECT (SELECT count(*) FROM main.{table})=(SELECT count(*) FROM reference.{table})"
        );
        assert!(
            conn.query_row(&q, [], |r| r.get::<_, bool>(0)).unwrap(),
            "{table}"
        );
    }
}
fn query(db: &Path, root: &Path, q: &str, owners: Vec<&str>, budget: usize) -> Value {
    execute(json!({"op":"rag_search","db":db,"roots":[root],"question":q,"owners":owners,"budget_bytes":budget})).unwrap()
}
fn compare_queries(a: &Path, b: &Path, root: &Path) {
    for (q, owners) in [
        ("verify transaction rollback recovery evidence", vec![]),
        ("transaction rollback recovery", vec!["owner-001"]),
        ("검증 café", vec![]),
        ("notfound", vec![]),
    ] {
        for budget in [512, 16000, 36000] {
            assert_eq!(
                query(a, root, q, owners.clone(), budget),
                query(b, root, q, owners.clone(), budget)
            );
        }
    }
}
fn receipt(mut v: Value) -> Value {
    v.as_object_mut().unwrap().remove("database");
    v
}

#[test]
fn append_prefix_matches_fresh_and_never_imports_public_rows() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let m = entries(&root, 24, 12);
    let out = d.path().join("append.db");
    let fresh = d.path().join("fresh.db");
    let mut index = store::VerifiedPrefixIndex::new(32 * 1024 * 1024).unwrap();
    index
        .append_and_publish(&out, manifest(&m[..16]), &roots)
        .unwrap();
    assert_eq!(index.source_count(), 16);
    // A writable public copy is not the authority for the next append.
    let c = Connection::open(&out).unwrap();
    c.execute("UPDATE source_chunks SET content='tampered'", [])
        .unwrap();
    drop(c);
    let got = index
        .append_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    let expected = store::rebuild_v2(&fresh, manifest(&m), &roots).unwrap();
    assert_eq!(receipt(got), receipt(expected.clone()));
    same(&out, &fresh);
    compare_queries(&out, &fresh, &root);
    assert_eq!(
        store::verify(&out, &roots).unwrap(),
        store::verify(&fresh, &roots).unwrap()
    );
    assert_eq!(index.source_count(), 24);
    let repeat = index
        .append_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    assert_eq!(receipt(repeat), receipt(expected));
    same(&out, &fresh);
}

#[test]
fn prefix_rejects_mutation_removal_reorder_and_unsafe_inputs_atomically() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let m = entries(&root, 6, 8);
    let out = d.path().join("append.db");
    let mut index = store::VerifiedPrefixIndex::new(8 * 1024 * 1024).unwrap();
    index
        .append_and_publish(&out, manifest(&m[..4]), &roots)
        .unwrap();
    let previous = fs::read(&out).unwrap();
    let mut wrong = m.clone();
    wrong.swap(0, 1);
    assert!(index
        .append_and_publish(&out, manifest(&wrong), &roots)
        .is_err());
    assert!(index
        .append_and_publish(&out, manifest(&m[..3]), &roots)
        .is_err());
    wrong = m.clone();
    wrong[0]["name"] = json!("new-owner");
    assert!(index
        .append_and_publish(&out, manifest(&wrong), &roots)
        .is_err());
    wrong = m.clone();
    wrong[5]["sha256"] = json!("0".repeat(64));
    assert!(index
        .append_and_publish(&out, manifest(&wrong), &roots)
        .is_err());
    wrong = m.clone();
    wrong[5]["references"] = json!([root.join("ref.md")]);
    assert!(index
        .append_and_publish(&out, manifest(&wrong), &roots)
        .is_err());
    wrong = m.clone();
    wrong[5]["skipped_references"] = json!(1);
    assert!(index
        .append_and_publish(&out, manifest(&wrong), &roots)
        .is_err());
    let outside = d.path().join("outside");
    fs::create_dir(&outside).unwrap();
    assert!(index
        .append_and_publish(&out, manifest(&m), &[outside])
        .is_err());
    wrong = m.clone();
    wrong[5] = m[4].clone();
    assert!(index
        .append_and_publish(&out, manifest(&wrong), &roots)
        .is_err());
    let v1 = d.path().join("v1.db");
    store::rebuild(&v1, manifest(&m[..1]), &roots).unwrap();
    let v1_bytes = fs::read(&v1).unwrap();
    assert!(index.append_and_publish(&v1, manifest(&m), &roots).is_err());
    assert_eq!(fs::read(&v1).unwrap(), v1_bytes);
    let p = PathBuf::from(m[0]["path"].as_str().unwrap());
    let text = fs::read(&p).unwrap();
    fs::write(&p, b"changed source").unwrap();
    wrong = m.clone();
    wrong[0]["sha256"] = json!(sha(b"changed source"));
    assert_eq!(
        index
            .append_and_publish(&out, manifest(&wrong), &roots)
            .unwrap_err(),
        "skill_rag_prefix_changed_rebuild_required"
    );
    assert_eq!(index.source_count(), 4);
    assert_eq!(fs::read(&out).unwrap(), previous);
    fs::write(&p, text).unwrap();
    index
        .append_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    assert_eq!(index.source_count(), 6);
}
#[test]
fn prefix_page_budget_is_enforced_and_failed_suffix_rolls_back() {
    assert!(store::VerifiedPrefixIndex::new(0).is_err());
    assert!(store::VerifiedPrefixIndex::new(8 * 1024 * 1024 * 1024 + 1).is_err());
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let m = entries(&root, 100, 16);
    let out = d.path().join("append.db");
    let mut index = store::VerifiedPrefixIndex::new(1024 * 1024).unwrap();
    index
        .append_and_publish(&out, manifest(&m[..1]), &roots)
        .unwrap();
    let before = fs::read(&out).unwrap();
    assert!(index
        .append_and_publish(&out, manifest(&m), &roots)
        .is_err());
    assert_eq!(index.source_count(), 1);
    assert_eq!(fs::read(&out).unwrap(), before);
    index
        .append_and_publish(&out, manifest(&m[..2]), &roots)
        .unwrap();
    assert_eq!(index.source_count(), 2);
}
fn stats(mut xs: Vec<f64>) -> Value {
    xs.sort_by(f64::total_cmp);
    json!({"p50_ms":xs[xs.len()/2],"p95_ms":xs[(xs.len()*95).div_ceil(100)-1],"samples_ms":xs})
}

#[test]
#[ignore = "manual guarded append-only SQL comparison"]
fn verified_prefix_comparison() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let m = entries(&root, 550, 16);
    let prefix = d.path().join("prefix.db");
    let fresh = d.path().join("fresh.db");
    let mut samples = [vec![], vec![]];
    let mut initial = Vec::new();
    for i in 0..6 {
        let mut index = store::VerifiedPrefixIndex::new(128 * 1024 * 1024).unwrap();
        let t = Instant::now();
        index
            .append_and_publish(&prefix, manifest(&m[..500]), &roots)
            .unwrap();
        let initial_ms = t.elapsed().as_secs_f64() * 1000.0;
        let mut receipts = [None, None];
        for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
            let t = Instant::now();
            let result = if arm == 0 {
                store::rebuild_v2(&fresh, manifest(&m), &roots)
            } else {
                index.append_and_publish(&prefix, manifest(&m), &roots)
            }
            .unwrap();
            let elapsed = t.elapsed().as_secs_f64() * 1000.0;
            receipts[arm] = Some(receipt(result));
            if i >= 1 {
                samples[arm].push(elapsed);
            }
        }
        assert_eq!(receipts[0], receipts[1]);
        same(&prefix, &fresh);
        if i == 0 {
            compare_queries(&prefix, &fresh, &root);
        }
        if i >= 1 {
            initial.push(initial_ms);
        }
    }
    let [before, after] = samples;
    println!(
        "VERIFIED_PREFIX={}",
        json!({"kind":"private_append_only_v2","sources_before":500,"sources_after":550,"sections_per_source":16,
        "pairs":5,"warmups":1,"initial_private_build_and_publish":stats(initial),"before":stats(before),"after":stats(after),
        "fresh_index_bytes":fs::metadata(&fresh).unwrap().len(),"append_index_bytes":fs::metadata(&prefix).unwrap().len(),
        "complete_logical_tables_equal":true,"query_fixture_equal":true,
        "scope":"all original sources reverified, append new SQL and FTS rows, full integrity checks and complete SQLite backup publication; no attachment reuse or external prior-index trust"})
    );
}
