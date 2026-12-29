//! Test-only, process-local verified parsed-cache rebuild experiment.
use super::*;
use std::{borrow::Cow, time::Instant};

type ParsedCache = BTreeMap<PathBuf, markdown::ParsedDocument>;

// Only accept a value produced in this process by the exact parser.
// Cache keys retain the lexical path (fallback owner name depends on it).
// Re-read with current allowed roots and caller pin on every cache hit.
fn cached_parse<'a>(
    entry: &Entry,
    roots: &Roots,
    cache: &'a ParsedCache,
) -> Result<(Cow<'a, markdown::ParsedDocument>, bool)> {
    if let Some(old) = cache.get(&entry.path) {
        let (canonical, raw) = source_guarded(
            &entry.path,
            entry.sha256.as_deref(),
            roots,
            "skill_rag_source_sha_drift",
        )?;
        let digest = sha(&raw);
        if old.path == display(&canonical)? && old.source_sha256 == digest {
            return Ok((Cow::Borrowed(old), true));
        }
    }
    // Conservative miss path: re-enter the existing guarded parser.
    // This may read a changed source twice; no unsafe cache is persisted.
    Ok((
        Cow::Owned(markdown::parse_guarded(
            &entry.path,
            entry.sha256.as_deref(),
            roots,
        )?),
        false,
    ))
}
fn cached_ingest(
    conn: &mut Connection,
    entries: Vec<Entry>,
    paths: &[PathBuf],
    cache: &ParsedCache,
) -> Result<(Stats, usize)> {
    let roots = Roots::new(paths)?;
    let tx = sql(conn.transaction())?;
    let mut stats = Stats::default();
    let mut reused = 0;
    let mut writer = Writer::new(&tx, Format::V1)?;
    for entry in entries {
        require(!entry.name.is_empty(), "evidence_rag_owner_required")?;
        let (parsed, hit) = cached_parse(&entry, &roots, cache)?;
        reused += usize::from(hit);
        writer.insert_source(&parsed, &entry.name, "skill", &mut stats)?;
        stats.skills += 1;
        stats.skipped_references += entry.skipped_references;
        // Declared references are re-read and parsed with the existing code.
        attachments(&mut writer, &entry, &roots, &mut stats, &mut None)?;
    }
    drop(writer);
    metadata(&tx, &stats, Format::V1)?;
    sql(tx.commit())?;
    Ok((stats, reused))
}

fn fixture(root: &Path, n: usize) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for i in 0..n {
        let dir = root.join(format!("skill-{i:05}"));
        fs::create_dir_all(dir.join("references")).unwrap();
        let path = dir.join("SKILL.md");
        let mut text=format!("---\nname: owner-{i:05}\ndescription: transaction recovery\n---\n# Transaction rollback\n");
        for j in 0..16 {
            text.push_str(&format!("## Procedure {j}\nVerify transaction rollback and preserve the snapshot and evidence.\n절차와 제약을 확인한다. references/guide.md\n"));
        }
        fs::write(&path, text).unwrap();
        fs::write(
            dir.join("references/guide.md"),
            "# Guide\nDo not discard verification evidence.\n",
        )
        .unwrap();
        paths.push(path);
    }
    paths
}
fn entries(paths: &[PathBuf]) -> Vec<Entry> {
    paths
        .iter()
        .enumerate()
        .map(|(i, path)| Entry {
            name: format!("owner-{i:05}"),
            path: path.clone(),
            sha256: None,
            references: if i % 8 == 0 {
                vec![path.parent().unwrap().join("references/guide.md")]
            } else {
                vec![]
            },
            skipped_references: 0,
        })
        .collect()
}
fn build_cache(paths: &[PathBuf], root: &Path) -> ParsedCache {
    let roots = Roots::new(&[root.to_owned()]).unwrap();
    paths
        .iter()
        .map(|path| {
            (
                path.clone(),
                markdown::parse_guarded(path, None, &roots).unwrap(),
            )
        })
        .collect()
}
fn build(db: &Path, paths: &[PathBuf], root: &Path, cache: Option<&ParsedCache>) -> (Value, usize) {
    let mut conn = Connection::open(db).unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let (stats, reused) = match cache {
        Some(cache) => cached_ingest(&mut conn, entries(paths), &[root.to_owned()], cache).unwrap(),
        None => (
            ingest(
                &mut conn,
                entries(paths),
                &[root.to_owned()],
                Format::V1,
                None,
            )
            .unwrap(),
            0,
        ),
    };
    check(&conn).unwrap();
    conn.close().unwrap();
    (serde_json::to_value(stats).unwrap(), reused)
}
fn logical(db: &Path) -> Value {
    use rusqlite::types::ValueRef;
    use sha2::{Digest, Sha256};
    let conn = Connection::open(db).unwrap();
    let mut result = serde_json::Map::new();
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
                let (tag, bytes): (u8, Vec<u8>) = match row.get_ref(i).unwrap() {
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
        result.insert(
            table.into(),
            json!({"rows":count,"sha256":format!("{:x}",hash.finalize())}),
        );
    }
    Value::Object(result)
}
fn modify(paths: &[PathBuf], n: usize) {
    for path in paths.iter().take(n) {
        let mut raw = fs::read_to_string(path).unwrap();
        raw.push_str("\n## Additional constraint\nDo not discard the source pin.\n");
        fs::write(path, raw).unwrap();
    }
}
#[test]
fn verified_parse_cache_rechecks_current_pin_roots_and_rebuild_rows() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let paths = fixture(&root, 8);
    let cache = build_cache(&paths, &root);
    modify(&paths, 1);
    let a = d.path().join("fresh.db");
    let b = d.path().join("cached.db");
    let (expected, _) = build(&a, &paths, &root, None);
    let (actual, reused) = build(&b, &paths, &root, Some(&cache));
    assert_eq!(reused, 7);
    assert_eq!(actual, expected);
    assert_eq!(logical(&a), logical(&b));
    let mut entry = entries(&paths).remove(1);
    entry.sha256 = Some("0".repeat(64));
    let roots = Roots::new(std::slice::from_ref(&root)).unwrap();
    assert_eq!(
        cached_parse(&entry, &roots, &cache).unwrap_err(),
        "skill_rag_source_sha_drift"
    );
    let outside = d.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let roots = Roots::new(&[outside]).unwrap();
    entry.sha256 = None;
    assert!(cached_parse(&entry, &roots, &cache).is_err());
}
fn stats(mut v: Vec<f64>) -> Value {
    v.sort_by(f64::total_cmp);
    json!({"p50_ms":v[v.len()/2],"p95_ms":v[(v.len()*95).div_ceil(100)-1],"samples_ms":v})
}
#[test]
#[ignore = "manual verified process-local parsed cache benchmark"]
fn rag_verified_parse_cache_comparison() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let paths = fixture(&root, 500);
    let t = Instant::now();
    let cache = build_cache(&paths, &root);
    let cache_build_ms = t.elapsed().as_secs_f64() * 1000.0;
    let cache_json_bytes: usize = cache
        .values()
        .map(|v| serde_json::to_vec(v).unwrap().len())
        .sum();
    modify(&paths, 5);
    let baseline = d.path().join("baseline.db");
    let candidate = d.path().join("candidate.db");
    let mut samples = [vec![], vec![]];
    let mut pin = None;
    let mut result = None;
    for i in 0..4 {
        for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
            let db = [&baseline, &candidate][arm];
            if db.exists() {
                fs::remove_file(db).unwrap();
            }
            let t = Instant::now();
            let (receipt, reused) = build(
                db,
                &paths,
                &root,
                if arm == 1 { Some(&cache) } else { None },
            );
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(reused, if arm == 1 { 495 } else { 0 });
            let rows = logical(db);
            if let Some(expected) = &pin {
                assert_eq!(&rows, expected);
            } else {
                pin = Some(rows);
            }
            if let Some(expected) = &result {
                assert_eq!(&receipt, expected);
            } else {
                result = Some(receipt);
            }
            if i > 0 {
                samples[arm].push(ms);
            }
        }
    }
    let [before, after] = samples;
    println!(
        "VERIFIED_PARSED_CACHE={}",
        json!({"kind":"process_local_verified_parse_cache","sources":500,
        "changed_sources":5,"reused_sources":495,"pairs":3,"warmups":1,
        "cache_build_ms":cache_build_ms,"cache_serialized_json_bytes":cache_json_bytes,
        "logical":pin,"before":stats(before),"after":stats(after),
        "scope":"actual guarded temporary source reads and full fresh SQL ingest/integrity checks; no production API or publication, no persistent prior-index trust, no allocator measurement"})
    );
}

#[test]
#[ignore = "manual bounded production cache comparison"]
fn bounded_v2_cache_comparison() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    let paths = fixture(&root, 500);
    let roots = [root.clone()];
    let db = d.path().join("index.db");
    let mut cache = RebuildCache::new(2000, 32 * 1024 * 1024).unwrap();
    let t = Instant::now();
    rebuild_v2_cached(&db, entries(&paths), &roots, &mut cache).unwrap();
    let cold_ms = t.elapsed().as_secs_f64() * 1000.0;
    let cold = cache.report();
    modify(&paths, 5);
    let mut times = [vec![], vec![]];
    let mut expected = None;
    let mut expected_rows = None;
    let mut reports = Vec::new();
    for i in 0..6 {
        for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
            let prior = cache.report();
            let t = Instant::now();
            let receipt = if arm == 0 {
                rebuild_v2(&db, entries(&paths), &roots)
            } else {
                rebuild_v2_cached(&db, entries(&paths), &roots, &mut cache)
            }
            .unwrap();
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let rows = logical(&db);
            if let Some(v) = &expected {
                assert_eq!(&receipt, v);
            } else {
                expected = Some(receipt);
            }
            if let Some(v) = &expected_rows {
                assert_eq!(&rows, v);
            } else {
                expected_rows = Some(rows);
            }
            if arm == 1 {
                let after = cache.report();
                let hits = after.hits - prior.hits;
                let misses = after.misses - prior.misses;
                assert_eq!(hits, if i == 0 { 558 } else { 563 });
                assert_eq!(misses, if i == 0 { 5 } else { 0 });
                reports.push(json!({"warmup":i==0,"hits":hits,"misses":misses,"retained_entries":after.retained_entries,
                    "retained_payload_bytes":after.retained_payload_bytes}));
            }
            if i >= 1 {
                times[arm].push(ms);
            }
        }
    }
    let [before, after] = times;
    println!(
        "BOUNDED_V2_CACHE={}",
        json!({"sources":500,"references":63,"changed_sources":5,"pairs":5,"warmups":1,
        "cold_cached_build_ms":cold_ms,"cold_report":cold,"reports":reports,
        "before":stats(before),"after":stats(after),"logical":expected_rows})
    );
}
