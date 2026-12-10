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

#[test]
fn mutable_suffix_matches_fresh_after_edits_deletions_reorders_and_empty() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let mut m = entries(&root, 24, 12);
    let out = d.path().join("mutable.db");
    let fresh = d.path().join("fresh.db");
    let mut index = store::VerifiedPrefixIndex::new(32 * 1024 * 1024).unwrap();
    index
        .append_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    let path = PathBuf::from(m[18]["path"].as_str().unwrap());
    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str("\n## New constraint\nAlways verify rollback before recovery.\n");
    fs::write(&path, &text).unwrap();
    m[18]["sha256"] = json!(sha(text.as_bytes()));
    for step in 0..6 {
        match step {
            0 => {}
            1 => {
                m.remove(10);
            }
            2 => m.swap(1, 3),
            3 => m[4]["name"] = json!("renamed"),
            4 => m.truncate(5),
            5 => m.clear(),
            _ => unreachable!(),
        }
        let got = index
            .replace_suffix_and_publish(&out, manifest(&m), &roots)
            .unwrap();
        let expected = store::rebuild_v2(&fresh, manifest(&m), &roots).unwrap();
        assert_eq!(receipt(got), receipt(expected));
        same(&out, &fresh);
        compare_queries(&out, &fresh, &root);
        assert_eq!(index.source_count(), m.len());
    }
    let new = entries(&root, 3, 3);
    index
        .append_and_publish(&out, manifest(&new), &roots)
        .unwrap();
    store::rebuild_v2(&fresh, manifest(&new), &roots).unwrap();
    same(&out, &fresh);
}

#[test]
fn mutable_suffix_failure_keeps_existing_database_and_prefix() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let m = entries(&root, 10, 12);
    let out = d.path().join("mutable.db");
    let fresh = d.path().join("fresh.db");
    let mut index = store::VerifiedPrefixIndex::new(8 * 1024 * 1024).unwrap();
    index
        .append_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    let original = fs::read(&out).unwrap();
    let mut changed = m.clone();
    changed.remove(5);
    changed[6]["sha256"] = json!("0".repeat(64));
    assert!(index
        .replace_suffix_and_publish(&out, manifest(&changed), &roots)
        .is_err());
    assert_eq!(index.source_count(), 10);
    assert_eq!(fs::read(&out).unwrap(), original);
    changed[6]["sha256"] = m[7]["sha256"].clone();
    index
        .replace_suffix_and_publish(&out, manifest(&changed), &roots)
        .unwrap();
    store::rebuild_v2(&fresh, manifest(&changed), &roots).unwrap();
    same(&out, &fresh);
}
#[test]
#[ignore = "manual mutable suffix benchmark"]
fn mutable_suffix_comparison() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let out = d.path().join("suffix.db");
    let fresh = d.path().join("fresh.db");
    let mut report = Vec::new();
    for (name, prefix) in [
        ("late_edit", 490usize),
        ("mid_edit", 250),
        ("early_edit", 0),
        ("delete_tail", 450),
    ] {
        let mut times = [vec![], vec![]];
        for i in 0..6 {
            let m = entries(&root, 500, 16);
            let mut index = store::VerifiedPrefixIndex::new(128 * 1024 * 1024).unwrap();
            index
                .append_and_publish(&out, manifest(&m), &roots)
                .unwrap();
            let mut changed = m;
            if name == "delete_tail" {
                changed.truncate(prefix);
            } else {
                let path = PathBuf::from(changed[prefix]["path"].as_str().unwrap());
                let mut text = fs::read_to_string(&path).unwrap();
                text.push_str("\n## Additional constraint\nNever skip source verification.\n");
                fs::write(&path, &text).unwrap();
                changed[prefix]["sha256"] = json!(sha(text.as_bytes()));
            }
            let mut receipts = [None, None];
            for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                let t = Instant::now();
                let result = if arm == 0 {
                    store::rebuild_v2(&fresh, manifest(&changed), &roots)
                } else {
                    index.replace_suffix_and_publish(&out, manifest(&changed), &roots)
                }
                .unwrap();
                if i > 0 {
                    times[arm].push(t.elapsed().as_secs_f64() * 1000.0);
                }
                receipts[arm] = Some(receipt(result));
            }
            assert_eq!(receipts[0], receipts[1]);
            same(&out, &fresh);
            if i == 0 {
                compare_queries(&out, &fresh, &root);
            }
        }
        let [before, after] = times;
        report.push(json!({"case":name,"sources":500,"reused_prefix":prefix,"before":stats(before),"after":stats(after),
            "fresh_bytes":fs::metadata(&fresh).unwrap().len(),"suffix_bytes":fs::metadata(&out).unwrap().len()}));
    }
    println!(
        "MUTABLE_SUFFIX={}",
        json!({"pairs":5,"warmups":1,"cases":report})
    );
}

#[test]
fn pinned_checkpoint_restores_only_authenticated_current_manifest() {
    use store::PinnedCheckpoint;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let m = entries(&root, 12, 8);
    let out = d.path().join("public.db");
    let cp = d.path().join("checkpoint.db");
    let fresh = d.path().join("fresh.db");
    let producer = sha(b"fixture producer identity");
    let mut index = store::VerifiedPrefixIndex::new(32 * 1024 * 1024).unwrap();
    assert!(index.checkpoint(&cp, &producer).is_err());
    index
        .append_and_publish(&out, manifest(&m[..8]), &roots)
        .unwrap();
    let receipt = index.checkpoint(&cp, &producer).unwrap();
    let pin = sha(&receipt);
    let bytes = fs::read(&cp).unwrap();
    assert!(index.checkpoint(&cp, &producer).is_err());
    assert_eq!(fs::read(&cp).unwrap(), bytes);
    drop(index);
    let pinned = || PinnedCheckpoint {
        database: &cp,
        receipt: &receipt,
        receipt_sha256: &pin,
        producer_sha256: &producer,
    };
    let restore = |checkpoint, entries, roots: &[PathBuf]| {
        store::VerifiedPrefixIndex::restore_pinned(checkpoint, 32 * 1024 * 1024, entries, roots)
    };
    let bad_producer = sha(b"different producer");
    assert!(restore(
        PinnedCheckpoint {
            producer_sha256: &bad_producer,
            ..pinned()
        },
        manifest(&m[..8]),
        &roots
    )
    .is_err());
    let wrong_pin = "0".repeat(64);
    assert!(restore(
        PinnedCheckpoint {
            receipt_sha256: &wrong_pin,
            ..pinned()
        },
        manifest(&m[..8]),
        &roots
    )
    .is_err());
    assert!(restore(pinned(), manifest(&m[..7]), &roots).is_err());
    let outside = d.path().join("outside");
    fs::create_dir(&outside).unwrap();
    assert!(restore(pinned(), manifest(&m[..8]), &[outside]).is_err());
    let mut forged = bytes.clone();
    let last = forged.len() - 1;
    forged[last] ^= 1;
    fs::write(&cp, &forged).unwrap();
    assert!(restore(pinned(), manifest(&m[..8]), &roots).is_err());
    fs::write(&cp, &bytes).unwrap();
    let source = PathBuf::from(m[2]["path"].as_str().unwrap());
    let raw = fs::read(&source).unwrap();
    fs::write(&source, b"changed").unwrap();
    let mut altered = m[..8].to_vec();
    altered[2]["sha256"] = json!(sha(b"changed"));
    assert!(restore(pinned(), manifest(&altered), &roots).is_err());
    fs::write(&source, raw).unwrap();
    // Restoring never imports the public output, even if it has changed.
    let conn = Connection::open(&out).unwrap();
    conn.execute("UPDATE source_chunks SET content='tampered'", [])
        .unwrap();
    drop(conn);
    let mut restored = restore(pinned(), manifest(&m[..8]), &roots).unwrap();
    assert_eq!(restored.source_count(), 8);
    restored
        .append_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    store::rebuild_v2(&fresh, manifest(&m), &roots).unwrap();
    same(&out, &fresh);
    compare_queries(&out, &fresh, &root);
    // Restore a checkpoint of a modified index with a new canonical suffix.
    let cp2 = d.path().join("checkpoint2.db");
    let mut changed = m.clone();
    changed.remove(6);
    changed.swap(2, 4);
    restored
        .replace_suffix_and_publish(&out, manifest(&changed), &roots)
        .unwrap();
    let receipt2 = restored.checkpoint(&cp2, &producer).unwrap();
    let pin2 = sha(&receipt2);
    drop(restored);
    let mut restored = restore(
        PinnedCheckpoint {
            database: &cp2,
            receipt: &receipt2,
            receipt_sha256: &pin2,
            producer_sha256: &producer,
        },
        manifest(&changed),
        &roots,
    )
    .unwrap();
    restored
        .replace_suffix_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    same(&out, &fresh);
}

#[test]
fn private_compaction_preserves_rows_order_pins_and_reclaims_free_pages() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let m = entries(&root, 64, 24);
    let out = d.path().join("compact.db");
    let fresh = d.path().join("fresh.db");
    let mut index = store::VerifiedPrefixIndex::new(32 * 1024 * 1024).unwrap();
    index
        .append_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    let kept = &m[..8];
    index
        .replace_suffix_and_publish(&out, manifest(kept), &roots)
        .unwrap();
    let before = index.storage().unwrap();
    let bytes = fs::read(&out).unwrap();
    let mut wrong = kept.to_vec();
    wrong[0]["sha256"] = json!("0".repeat(64));
    assert!(index
        .compact_and_publish(&out, manifest(&wrong), &roots)
        .is_err());
    assert_eq!(fs::read(&out).unwrap(), bytes);
    let result = index
        .compact_and_publish(&out, manifest(kept), &roots)
        .unwrap();
    assert_eq!(result["before"], before);
    assert_eq!(result["after"]["free_pages"], 0);
    assert!(
        result["after"]["database_bytes"].as_u64().unwrap()
            < before["database_bytes"].as_u64().unwrap()
    );
    assert_eq!(
        result["after"]["database_bytes"].as_u64().unwrap(),
        fs::metadata(&out).unwrap().len()
    );
    store::rebuild_v2(&fresh, manifest(kept), &roots).unwrap();
    same(&out, &fresh);
    compare_queries(&out, &fresh, &root);
    // Reuse remains valid after VACUUM.
    index
        .append_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    store::rebuild_v2(&fresh, manifest(&m), &roots).unwrap();
    same(&out, &fresh);
}
#[test]
#[ignore = "manual verified storage compaction comparison"]
fn compaction_storage_comparison() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let m = entries(&root, 500, 16);
    let out = d.path().join("compact.db");
    let fresh = d.path().join("fresh.db");
    let mut index = store::VerifiedPrefixIndex::new(128 * 1024 * 1024).unwrap();
    index
        .append_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    let initial = index.storage().unwrap();
    index
        .replace_suffix_and_publish(&out, manifest(&m[..100]), &roots)
        .unwrap();
    let t = Instant::now();
    let report = index
        .compact_and_publish(&out, manifest(&m[..100]), &roots)
        .unwrap();
    let elapsed = t.elapsed().as_secs_f64() * 1000.0;
    store::rebuild_v2(&fresh, manifest(&m[..100]), &roots).unwrap();
    same(&out, &fresh);
    compare_queries(&out, &fresh, &root);
    println!(
        "COMPACTION_STORAGE={}",
        json!({"sources_before":500,"sources_after":100,"initial":initial,"compaction":report,
        "observations":1,"elapsed_ms":elapsed,"fresh_bytes":fs::metadata(&fresh).unwrap().len(),
        "logical_tables_equal":true,"search_equal":true})
    );
}

#[test]
fn attached_manifest_reuses_groups_and_restores_pinned_checkpoint() {
    use store::PinnedCheckpoint;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let mut m = entries(&root, 12, 8);
    for (i, e) in m.iter_mut().enumerate() {
        let reference = root.join(format!("reference-{i:03}.md"));
        let script = root.join(format!("script-{i:03}.rs"));
        fs::write(
            &reference,
            "# Guard\nDo not omit verification constraints.\n",
        )
        .unwrap();
        fs::write(&script, "fn verify() {}\n").unwrap();
        e["references"] = json!([reference, script]);
    }
    let out = d.path().join("group.db");
    let fresh = d.path().join("fresh.db");
    let mut index = store::VerifiedPrefixIndex::new(32 * 1024 * 1024).unwrap();
    index
        .replace_manifest_and_publish(&out, manifest(&m[..10]), &roots)
        .unwrap();
    let got = index
        .replace_manifest_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    let expected = store::rebuild_v2(&fresh, manifest(&m), &roots).unwrap();
    assert_eq!(receipt(got), receipt(expected));
    same(&out, &fresh);
    let reference = PathBuf::from(m[9]["references"][0].as_str().unwrap());
    fs::write(
        &reference,
        "# Changed reference\nVerify snapshot integrity before recovery.\n",
    )
    .unwrap();
    index
        .replace_manifest_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    store::rebuild_v2(&fresh, manifest(&m), &roots).unwrap();
    same(&out, &fresh);
    m[6]["references"].as_array_mut().unwrap().swap(0, 1);
    m.remove(7);
    m.swap(2, 3);
    index
        .replace_manifest_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    store::rebuild_v2(&fresh, manifest(&m), &roots).unwrap();
    same(&out, &fresh);
    compare_queries(&out, &fresh, &root);
    let bytes = fs::read(&out).unwrap();
    let bad = root.join("invalid.bin");
    fs::write(&bad, b"unsupported").unwrap();
    let mut wrong = m.clone();
    wrong.last_mut().unwrap()["references"] = json!([bad]);
    assert!(index
        .replace_manifest_and_publish(&out, manifest(&wrong), &roots)
        .is_err());
    let outside = d.path().join("outside.md");
    fs::write(&outside, "# Outside").unwrap();
    wrong = m.clone();
    wrong.last_mut().unwrap()["references"] = json!([outside]);
    assert!(index
        .replace_manifest_and_publish(&out, manifest(&wrong), &roots)
        .is_err());
    let broken = root.join("broken.md");
    fs::write(&broken, [0xff, 0xfe]).unwrap();
    wrong = m.clone();
    wrong.last_mut().unwrap()["references"] = json!([broken]);
    assert!(index
        .replace_manifest_and_publish(&out, manifest(&wrong), &roots)
        .is_err());
    wrong = m.clone();
    wrong[2]["skipped_references"] = json!(1);
    assert!(index
        .replace_manifest_and_publish(&out, manifest(&wrong), &roots)
        .is_err());
    assert_eq!(fs::read(&out).unwrap(), bytes);
    assert!(index
        .append_and_publish(&out, manifest(&m), &roots)
        .is_err());
    let checkpoint = d.path().join("group-checkpoint.db");
    let producer = sha(b"fixture producer");
    let raw = index.checkpoint(&checkpoint, &producer).unwrap();
    let parsed: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(parsed["version"], "verified-prefix-checkpoint.v2");
    let pin = sha(&raw);
    drop(index);
    let mut restored = store::VerifiedPrefixIndex::restore_pinned(
        PinnedCheckpoint {
            database: &checkpoint,
            receipt: &raw,
            receipt_sha256: &pin,
            producer_sha256: &producer,
        },
        32 * 1024 * 1024,
        manifest(&m),
        &roots,
    )
    .unwrap();
    m[8]["references"].as_array_mut().unwrap().pop();
    restored
        .replace_manifest_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    store::rebuild_v2(&fresh, manifest(&m), &roots).unwrap();
    same(&out, &fresh);
    restored
        .compact_and_publish(&out, manifest(&m), &roots)
        .unwrap();
    same(&out, &fresh);
}
#[test]
#[ignore = "manual attachment group suffix comparison"]
fn attachment_group_comparison() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let roots = [root.clone()];
    let out = d.path().join("group.db");
    let fresh = d.path().join("fresh.db");
    let mut times = [vec![], vec![]];
    for i in 0..6 {
        let mut m = entries(&root, 300, 16);
        for (j, e) in m.iter_mut().enumerate() {
            let r = root.join(format!("reference-{j:03}.md"));
            fs::write(&r, "# Verification\nDo not omit snapshot constraints.\n").unwrap();
            e["references"] = json!([r]);
        }
        let mut index = store::VerifiedPrefixIndex::new(128 * 1024 * 1024).unwrap();
        index
            .replace_manifest_and_publish(&out, manifest(&m), &roots)
            .unwrap();
        let reference = PathBuf::from(m[290]["references"][0].as_str().unwrap());
        fs::write(&reference, "# Changed\nAlways verify recovery evidence.\n").unwrap();
        let mut receipts = [None, None];
        for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
            let t = Instant::now();
            let r = if arm == 0 {
                store::rebuild_v2(&fresh, manifest(&m), &roots)
            } else {
                index.replace_manifest_and_publish(&out, manifest(&m), &roots)
            }
            .unwrap();
            if i > 0 {
                times[arm].push(t.elapsed().as_secs_f64() * 1000.0);
            }
            receipts[arm] = Some(receipt(r));
        }
        assert_eq!(receipts[0], receipts[1]);
        same(&out, &fresh);
        if i == 0 {
            compare_queries(&out, &fresh, &root);
        }
    }
    let [before, after] = times;
    println!(
        "ATTACHMENT_GROUP={}",
        json!({"main_sources":300,"references":300,"reused_groups":290,"pairs":5,"warmups":1,"before":stats(before),"after":stats(after),"logical_tables_equal":true,"search_equal":true})
    );
}
