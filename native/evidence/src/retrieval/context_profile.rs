//! Manual substage diagnostic. No production instrumentation or authority changes.
use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Sample {
    diversity: Duration,
    roots: Duration,
    guard: Duration,
    selection: Duration,
    miss: Duration,
    hit: Duration,
    total: Duration,
    guard_queries: usize,
    guard_found: usize,
    guard_added: usize,
    misses: usize,
    hits: usize,
}
fn observed_assembly(
    conn: &Connection,
    mut ranked: Vec<Value>,
    budget: usize,
    paths: &[PathBuf],
) -> Result<(Context, Sample)> {
    let began = Instant::now();
    require(
        (1..=36_000).contains(&budget),
        "skill_rag_context_budget_invalid",
    )?;
    let mut sample = Sample::default();
    let mut context = Context::default();
    let mut seen = BTreeSet::new();
    let mut cache = Cache::new();
    let t = Instant::now();
    let roots = Roots::new(paths)?;
    sample.roots = t.elapsed();
    let t = Instant::now();
    let order = diversity(&ranked, "retrieval_score", "skill_name")?;
    sample.diversity = t.elapsed();
    for i in order {
        let t = Instant::now();
        let hit = std::mem::take(&mut ranked[i]);
        let id = fields(&hit, "chunk_id")?;
        if seen.contains(id) {
            sample.selection += t.elapsed();
            continue;
        }
        let needs_guard = guard_needed(&hit);
        let mut chosen = Vec::new();
        sample.selection += t.elapsed();
        if needs_guard {
            let t = Instant::now();
            let parent = nearest_guard(conn, &hit)?;
            sample.guard += t.elapsed();
            sample.guard_queries += 1;
            if let Some(parent) = parent {
                sample.guard_found += 1;
                if !seen.contains(fields(&parent, "chunk_id")?) {
                    sample.guard_added += 1;
                    chosen.push(parent);
                }
            }
        }
        let t = Instant::now();
        chosen.push(hit);
        let cost = cost(chosen.iter())?;
        if cost > budget - context.used {
            context.skipped += 1;
            sample.selection += t.elapsed();
            continue;
        }
        sample.selection += t.elapsed();
        for row in &chosen {
            let prior = cache.len();
            let t = Instant::now();
            verify_hit(row, &roots, &mut cache)?;
            let elapsed = t.elapsed();
            if cache.len() == prior {
                sample.hits += 1;
                sample.hit += elapsed;
            } else {
                sample.misses += 1;
                sample.miss += elapsed;
            }
            let t = Instant::now();
            seen.insert(fields(row, "chunk_id")?.to_owned());
            sample.selection += t.elapsed();
        }
        let t = Instant::now();
        context.used += cost;
        context.hits.extend(chosen);
        sample.selection += t.elapsed();
    }
    sample.total = began.elapsed();
    Ok((context, sample))
}

fn report(name: &str, values: &[Sample], normal: &[f64], context: &Context) -> Value {
    let mut rows = serde_json::Map::new();
    type Stage = (&'static str, fn(&Sample) -> Duration);
    let stages: [Stage; 7] = [
        ("roots", |s: &Sample| s.roots),
        ("diversity", |s: &Sample| s.diversity),
        ("guard_query", |s: &Sample| s.guard),
        ("selection", |s: &Sample| s.selection),
        ("verify_cache_miss", |s: &Sample| s.miss),
        ("verify_cache_hit", |s: &Sample| s.hit),
        ("observed_total", |s: &Sample| s.total),
    ];
    for (label, field) in stages {
        let xs = values
            .iter()
            .map(|s| field(s).as_secs_f64() * 1000.0)
            .collect();
        rows.insert(label.into(), stats(xs));
    }
    rows.insert("normal_assembly".into(), stats(normal.to_vec()));
    let first = &values[0];
    for s in values {
        assert_eq!(
            (
                s.guard_queries,
                s.guard_found,
                s.guard_added,
                s.misses,
                s.hits
            ),
            (
                first.guard_queries,
                first.guard_found,
                first.guard_added,
                first.misses,
                first.hits
            )
        );
    }
    json!({"fixture":name,"stages":rows,"selected":context.hits.len(),"skipped":context.skipped,
        "used_bytes":context.used,"guard_queries":first.guard_queries,
        "guard_found":first.guard_found,"guard_added_before_budget":first.guard_added,
        "verified_unique_sources":first.misses,"verified_cached_chunks":first.hits})
}
fn stats(mut xs: Vec<f64>) -> Value {
    xs.sort_by(f64::total_cmp);
    json!({"p50_ms":xs[xs.len()/2],"p95_ms":xs[(xs.len()*95).div_ceil(100)-1],"samples_ms":xs})
}
fn fixture(root: &std::path::Path, guarded: bool, count: usize) -> Vec<store::Entry> {
    (0..count).map(|i| {
        let path=root.join(format!("source-{i:04}.md"));
        let mut text=format!("# Source {i}\n");
        if guarded {
            text.push_str("## Preconditions\nRequired: verify transaction rollback snapshot and artifact evidence.\n");
        }
        for j in 0..8 {
            if guarded {
                text.push_str(&format!("## Procedure {j}\nRun transaction rollback and verify the snapshot and artifact evidence.\n"));
            } else {
                text.push_str(&format!("## Procedure {j}\nVerify transaction rollback before recovery. Preserve the snapshot and artifact evidence.\n"));
            }
        }
        std::fs::write(&path,text).unwrap();
        store::Entry{name:format!("owner-{i:04}"),path,sha256:None,references:vec![],skipped_references:0}
    }).collect()
}
#[test]
#[ignore = "manual context assembly substage profile"]
fn rag_context_substages() {
    let mut cases = Vec::new();
    for guarded in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("corpus");
        std::fs::create_dir(&root).unwrap();
        let db = d.path().join("index.sqlite3");
        let roots = vec![root.clone()];
        store::rebuild(&db, fixture(&root, guarded, 80), &roots).unwrap();
        let tokens = terms(
            "Verify transaction rollback snapshot recovery artifact evidence",
            &["verify transaction".into()],
            &[],
        )
        .unwrap();
        let conn = store::open(&db).unwrap();
        let mut rows = candidates(&conn, &tokens, &[], &[], 256).unwrap();
        for hit in &mut rows {
            rank(hit, &tokens).unwrap();
        }
        rows.sort_by(|a, b| {
            b["retrieval_score"]
                .as_u64()
                .cmp(&a["retrieval_score"].as_u64())
                .then(a["chunk_id"].as_str().cmp(&b["chunk_id"].as_str()))
        });
        for budget in [512, 16_000, 36_000] {
            let expected = assemble(&conn, rows.clone(), budget, &roots).unwrap();
            let expected_json = serde_json::to_value(&expected).unwrap();
            let mut samples = Vec::new();
            let mut normal = Vec::new();
            for i in 0..23 {
                let mut probe = None;
                let mut plain = None;
                for mode in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                    let rows = rows.clone();
                    if mode == 0 {
                        let (actual, sample) =
                            observed_assembly(&conn, rows, budget, &roots).unwrap();
                        assert_eq!(serde_json::to_value(actual).unwrap(), expected_json);
                        probe = Some(sample);
                    } else {
                        let t = Instant::now();
                        let actual = assemble(&conn, rows, budget, &roots).unwrap();
                        plain = Some(t.elapsed().as_secs_f64() * 1000.0);
                        assert_eq!(serde_json::to_value(actual).unwrap(), expected_json);
                    }
                }
                if i >= 2 {
                    samples.push(probe.unwrap());
                    normal.push(plain.unwrap());
                }
            }
            let mut record = report(
                if guarded { "guard_rich" } else { "original" },
                &samples,
                &normal,
                &expected,
            );
            record["budget_bytes"] = json!(budget);
            record["candidates"] = json!(rows.len());
            cases.push(record);
        }
    }
    println!(
        "RAG_CONTEXT_PROFILE={}",
        json!({"warmups":2,"samples_per_case":21,"cases":cases})
    );
}

fn search_args(db: &std::path::Path, root: &std::path::Path, budget: usize) -> Search {
    Search {
        db: db.to_owned(),
        roots: vec![root.to_owned()],
        question: "Verify transaction rollback snapshot recovery artifact evidence".into(),
        aliases: vec!["verify transaction".into()],
        ignored_terms: vec![],
        owners: vec![],
        dimensions: vec![],
        budget_bytes: budget,
    }
}

// Reconstruct the previous autocommit search path independently of search().
fn autocommit_search(args: Search) -> Result<Value> {
    let tokens = terms(&args.question, &args.aliases, &args.ignored_terms)?;
    let conn = store::open(&args.db)?;
    let mut rows = candidates(&conn, &tokens, &args.owners, &args.dimensions, 256)?;
    for hit in &mut rows {
        rank(hit, &tokens)?;
    }
    rows.sort_by(|a, b| {
        b["retrieval_score"]
            .as_u64()
            .cmp(&a["retrieval_score"].as_u64())
            .then(a["chunk_id"].as_str().cmp(&b["chunk_id"].as_str()))
    });
    let count = rows.len();
    let state = assemble(&conn, rows, args.budget_bytes, &args.roots)?;
    Ok(result(&args, state, count))
}

#[test]
fn read_snapshot_preserves_guard_selection_budgets_and_drift() {
    for guarded in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("corpus");
        std::fs::create_dir(&root).unwrap();
        let db = d.path().join("index.sqlite3");
        store::rebuild(&db, fixture(&root, guarded, 5), std::slice::from_ref(&root)).unwrap();
        for budget in [1, 512, 16_000, 36_000] {
            let expected = autocommit_search(search_args(&db, &root, budget)).unwrap();
            assert_eq!(search(search_args(&db, &root, budget)).unwrap(), expected);
        }
        for entry in std::fs::read_dir(&root).unwrap() {
            std::fs::write(entry.unwrap().path(), "modified after indexing").unwrap();
        }
        let expected = autocommit_search(search_args(&db, &root, 16_000)).unwrap_err();
        assert_eq!(
            search(search_args(&db, &root, 16_000)).unwrap_err(),
            expected
        );
    }
}

#[test]
#[ignore = "manual paired read snapshot benchmark"]
fn rag_search_snapshot_comparison() {
    let mut cases = Vec::new();
    for guarded in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("corpus");
        std::fs::create_dir(&root).unwrap();
        let db = d.path().join("index.sqlite3");
        store::rebuild(
            &db,
            fixture(&root, guarded, 80),
            std::slice::from_ref(&root),
        )
        .unwrap();
        for budget in [512, 16_000, 36_000] {
            let expected = autocommit_search(search_args(&db, &root, budget)).unwrap();
            let mut baseline = Vec::new();
            let mut snapshot = Vec::new();
            for i in 0..33 {
                let mut elapsed = [0.0; 2];
                for mode in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                    let args = search_args(&db, &root, budget);
                    let start = Instant::now();
                    let actual = if mode == 0 {
                        autocommit_search(args)
                    } else {
                        search(args)
                    }
                    .unwrap();
                    elapsed[mode] = start.elapsed().as_secs_f64() * 1000.0;
                    assert_eq!(actual, expected);
                }
                if i >= 2 {
                    baseline.push(elapsed[0]);
                    snapshot.push(elapsed[1]);
                }
            }
            cases.push(json!({
                "fixture": if guarded {"guard_rich"} else {"original"},
                "budget_bytes":budget,
                "candidate_count":expected["candidate_count"],
                "selected_chunk_count":expected["selected_chunk_count"],
                "baseline":stats(baseline),
                "snapshot":stats(snapshot)
            }));
        }
    }
    println!(
        "RAG_SNAPSHOT_COMPARISON={}",
        json!({"warmups":2,"pairs":31,"cases":cases})
    );
}

// Regression oracles for the optimized read snapshot. The unoptimized
// nearest_guard() query remains the independent selection oracle.
#[test]
fn cached_guard_selection_matches_sql_including_extreme_lines() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../../schema.sql"))
        .unwrap();
    for source in 1i64..=3 {
        conn.execute(
            "INSERT INTO source_documents VALUES (?1,?2,?3,'skill','pin',1,'','test','{}')",
            rusqlite::params![source, format!("owner-{source}"), format!("path-{source}")],
        )
        .unwrap();
    }
    let insert = |id: &str, source: i64, ordinal: i64, line: i64, guard: bool| {
        conn.execute(
            "INSERT INTO source_chunks VALUES (?1,?2,?3,'[]',?4,?4,0,1,0,1,'pin','x','{}')",
            rusqlite::params![id, source, ordinal, line],
        )
        .unwrap();
        if guard {
            conn.execute(
                "INSERT INTO chunk_facets VALUES (?1,'constraint','{}')",
                [id],
            )
            .unwrap();
        }
    };
    insert("none", 1, 0, 10, false);
    insert("single", 2, 0, -1, true);
    insert("single-body", 2, 1, 10, false);
    insert("left", 3, 0, 10, true);
    insert("right", 3, 1, 20, true);
    insert("body", 3, 2, 15, false);
    let rows = [
        (1, "none", 10),
        (2, "single", -1),
        (2, "single-body", 10),
        (2, "single-body", i64::MAX),
        (2, "single-body", 11),
        (2, "single", -1),
        (3, "body", 15),
        (3, "left", 10),
        (3, "right", 20),
    ]
    .map(|(source, id, line)| {
        json!({"source_id":source,"chunk_id":id,
        "start_line":line,"facets":{"procedure":true}})
    });
    let order: Vec<_> = (0..rows.len()).collect();
    let mut index = GuardIndex::load(&conn, &rows, &order).unwrap();
    assert_eq!(index.rows.get(&1).map(Vec::len), None);
    assert_eq!(index.rows.get(&2).map(Vec::len), Some(1));
    assert_eq!(index.rows.get(&3).map(Vec::len), Some(2));
    for hit in &rows {
        let expected = nearest_guard(&conn, hit);
        let actual = index
            .nearest(&conn, hit)
            .map(|v| v.map(|r| r.as_ref().clone()));
        assert_eq!(actual, expected);
    }
    // The second candidate's subtraction reaches MIN; it must still
    // execute SQLite's abs() error path even after priming the cache.
    assert!(nearest_guard(&conn, &rows[3]).is_err());
}

#[test]
fn whole_source_digest_reuse_does_not_accept_bad_chunk_pin_or_drift() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("whole.md");
    let raw = "transaction rollback\n".as_bytes();
    std::fs::write(&path, raw).unwrap();
    let pin = sha(raw);
    let roots = Roots::new(&[d.path().to_owned()]).unwrap();
    let mut cache = Cache::new();
    let whole = json!({"source_path":path,"source_sha256":pin,
        "content_sha256":pin,"content":std::str::from_utf8(raw).unwrap(),
        "start_byte":0,"end_byte":raw.len()});
    verify_hit(&whole, &roots, &mut cache).unwrap();
    assert_eq!(cache.len(), 1);
    let mut bad = whole.clone();
    bad["content_sha256"] = json!("0".repeat(64));
    assert_eq!(
        verify_hit(&bad, &roots, &mut cache).unwrap_err(),
        "skill_rag_chunk_source_mismatch"
    );
    let mut part = whole.clone();
    part["content"] = json!("transaction");
    part["end_byte"] = json!(11);
    part["content_sha256"] = json!(sha(b"transaction"));
    verify_hit(&part, &roots, &mut cache).unwrap();
    part["content_sha256"] = json!(pin);
    assert!(verify_hit(&part, &roots, &mut cache).is_err());
    std::fs::write(&path, b"changed").unwrap();
    // A new search must still verify the original source pin against disk.
    assert_eq!(
        verify_hit(&whole, &roots, &mut Cache::new()).unwrap_err(),
        "skill_rag_source_sha_drift_reindex_required"
    );
}

proptest::proptest! {
    #[test]
    fn raw_hex_comparison_matches_legacy_sha(
        bytes in proptest::collection::vec(proptest::prelude::any::<u8>(),0..1024),
        pin in ".{0,100}",
    ) {
        let expected=sha(&bytes);
        proptest::prop_assert!(chunk_sha_matches(&bytes,&expected));
        proptest::prop_assert_eq!(chunk_sha_matches(&bytes,&pin),expected==pin);
        proptest::prop_assert_eq!(chunk_sha_matches(&bytes,&expected.to_ascii_uppercase()),
            expected==expected.to_ascii_uppercase());
    }
}

// A writer starts only after a reader has acquired the candidate snapshot.
// Both arms hold the same read transaction; only guard-query reuse differs.
fn overlapping_writer(
    db: &std::path::Path,
    root: &std::path::Path,
    cached: bool,
    expected: &Value,
) -> (f64, f64) {
    use std::sync::mpsc::sync_channel;
    std::thread::scope(|scope| {
        let (ready_tx, ready_rx) = sync_channel(0);
        let (release_tx, release_rx) = sync_channel(0);
        let reader = scope.spawn(move || {
            let args = search_args(db, root, 16_000);
            let tokens = terms(&args.question, &args.aliases, &args.ignored_terms).unwrap();
            let mut conn = store::open(db).unwrap();
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)
                .unwrap();
            let mut rows = candidates(&tx, &tokens, &args.owners, &args.dimensions, 256).unwrap();
            for hit in &mut rows {
                rank(hit, &tokens).unwrap();
            }
            rows.sort_by(|a, b| {
                b["retrieval_score"]
                    .as_u64()
                    .cmp(&a["retrieval_score"].as_u64())
                    .then(a["chunk_id"].as_str().cmp(&b["chunk_id"].as_str()))
            });
            let count = rows.len();
            ready_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            let t = Instant::now();
            let state = assemble_inner(&tx, rows, args.budget_bytes, &args.roots, cached).unwrap();
            tx.commit().unwrap();
            let elapsed = t.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(result(&args, state, count), *expected);
            elapsed
        });
        let mut writer = Connection::open(db).unwrap();
        writer.busy_timeout(Duration::from_secs(5)).unwrap();
        ready_rx.recv().unwrap();
        let tx = writer
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        assert_eq!(tx.execute("UPDATE index_metadata SET value=CAST(value AS INTEGER)+1 WHERE name='contention_probe'",[]).unwrap(),1);
        release_tx.send(()).unwrap();
        let t = Instant::now();
        tx.commit().unwrap();
        let write = t.elapsed().as_secs_f64() * 1000.0;
        (reader.join().unwrap(), write)
    })
}
#[test]
#[ignore = "manual synchronized reader/writer contention benchmark"]
fn rag_guard_writer_contention() {
    let mut cases = Vec::new();
    for journal in ["DELETE", "WAL"] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("corpus");
        std::fs::create_dir(&root).unwrap();
        let db = d.path().join("index.sqlite3");
        store::rebuild(&db, fixture(&root, true, 80), std::slice::from_ref(&root)).unwrap();
        {
            let conn = Connection::open(&db).unwrap();
            let mode: String = conn
                .query_row(&format!("PRAGMA journal_mode={journal}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(mode.to_ascii_uppercase(), journal);
            conn.execute(
                "INSERT INTO index_metadata VALUES ('contention_probe','0')",
                [],
            )
            .unwrap();
        }
        let expected = search(search_args(&db, &root, 16_000)).unwrap();
        let mut times: [[Vec<f64>; 2]; 2] = Default::default();
        for i in 0..12 {
            for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                let (r, w) = overlapping_writer(&db, &root, arm == 1, &expected);
                if i > 0 {
                    times[arm][0].push(r);
                    times[arm][1].push(w);
                }
            }
        }
        let conn = Connection::open(&db).unwrap();
        let writes: i64 = conn
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM index_metadata WHERE name='contention_probe'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(writes, 24);
        let [[base_r, base_w], [opt_r, opt_w]] = times;
        cases.push(json!({"journal_mode":journal,"commits":writes,
            "baseline_reader":stats(base_r),"optimized_reader":stats(opt_r),
            "baseline_writer_commit":stats(base_w),"optimized_writer_commit":stats(opt_w)}));
    }
    println!(
        "RAG_WRITER_CONTENTION={}",
        json!({"warmups_per_arm":1,"pairs":11,"cases":cases})
    );
}

#[test]
#[ignore = "manual guarded I/O and digest microbenchmark"]
fn rag_guarded_io_and_digest_cost() {
    use std::hint::black_box;
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("verified.txt");
    let roots = Roots::new(&[d.path().to_owned()]).unwrap();
    let mut cases = Vec::new();
    for size in [1024, 90_000] {
        let bytes = vec![b'x'; size];
        std::fs::write(&path, &bytes).unwrap();
        let pin = sha(&bytes);
        let mut times: [Vec<f64>; 5] = Default::default();
        for i in 0..33 {
            for arm in if i % 2 == 0 {
                [0, 1, 2, 3, 4]
            } else {
                [4, 3, 2, 1, 0]
            } {
                let repetitions = if arm < 2 { 1 } else { 100 };
                let t = Instant::now();
                for _ in 0..repetitions {
                    match arm {
                        0 => {
                            let raw = std::fs::read(black_box(&path)).unwrap();
                            black_box(raw);
                        }
                        1 => {
                            let raw =
                                source_verified_guarded(black_box(&path), black_box(&pin), &roots)
                                    .unwrap();
                            black_box(raw);
                        }
                        2 => {
                            assert!(sha(black_box(&bytes)) == *black_box(&pin));
                        }
                        3 => {
                            assert!(chunk_sha_matches(black_box(&bytes), black_box(&pin)));
                        }
                        _ => {
                            assert!(black_box(pin.as_str()) == black_box(pin.as_str()));
                        }
                    }
                }
                if i >= 2 {
                    times[arm].push(t.elapsed().as_secs_f64() * 1000.0 / repetitions as f64);
                }
            }
        }
        let [read, verified, formatted, raw_hex, reused] = times;
        cases.push(json!({"bytes":size,"raw_read":stats(read),"guarded_read_and_source_hash":stats(verified),
            "formatted_chunk_sha":stats(formatted),"raw_hex_chunk_sha":stats(raw_hex),
            "already_verified_full_source_pin_compare":stats(reused)}));
    }
    println!(
        "RAG_IO_DIGEST_COST={}",
        json!({"warmups":2,"samples":31,
        "hash_repetitions_per_sample":100,"cases":cases})
    );
}

#[test]
#[ignore = "manual paired guard-index assembly benchmark"]
fn rag_guard_index_comparison() {
    let mut cases = Vec::new();
    for guarded in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("corpus");
        std::fs::create_dir(&root).unwrap();
        let db = d.path().join("index.sqlite3");
        store::rebuild(
            &db,
            fixture(&root, guarded, 80),
            std::slice::from_ref(&root),
        )
        .unwrap();
        let tokens = terms(
            "Verify transaction rollback snapshot recovery artifact evidence",
            &["verify transaction".into()],
            &[],
        )
        .unwrap();
        let mut conn = store::open(&db).unwrap();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)
            .unwrap();
        let mut rows = candidates(&tx, &tokens, &[], &[], 256).unwrap();
        for hit in &mut rows {
            rank(hit, &tokens).unwrap();
        }
        rows.sort_by(|a, b| {
            b["retrieval_score"]
                .as_u64()
                .cmp(&a["retrieval_score"].as_u64())
                .then(a["chunk_id"].as_str().cmp(&b["chunk_id"].as_str()))
        });
        let order = diversity(&rows, "retrieval_score", "skill_name").unwrap();
        let guard_candidates = order.iter().filter(|&&i| guard_needed(&rows[i])).count();
        let guard_sources: BTreeSet<_> = order
            .iter()
            .filter(|&&i| guard_needed(&rows[i]))
            .filter_map(|&i| rows[i]["source_id"].as_i64())
            .collect();
        let index = GuardIndex::load(&tx, &rows, &order).unwrap();
        let absent = guard_sources
            .iter()
            .filter(|s| !index.rows.contains_key(s))
            .count();
        let single = index.rows.values().filter(|r| r.len() == 1).count();
        let multi = index.rows.values().filter(|r| r.len() > 1).count();
        for budget in [512, 16_000, 36_000] {
            let expected = serde_json::to_value(
                assemble_inner(
                    &tx,
                    rows.clone(),
                    budget,
                    std::slice::from_ref(&root),
                    false,
                )
                .unwrap(),
            )
            .unwrap();
            let mut times = [vec![], vec![]];
            for i in 0..33 {
                for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                    let input = rows.clone();
                    let t = Instant::now();
                    let state =
                        assemble_inner(&tx, input, budget, std::slice::from_ref(&root), arm == 1)
                            .unwrap();
                    let elapsed = t.elapsed().as_secs_f64() * 1000.0;
                    assert_eq!(serde_json::to_value(state).unwrap(), expected);
                    if i >= 2 {
                        times[arm].push(elapsed);
                    }
                }
            }
            let [before, after] = times;
            cases.push(json!({"fixture":if guarded {"guard_rich"} else {"original"},"budget_bytes":budget,
                "guard_candidate_count":guard_candidates,"guard_source_count":guard_sources.len(),
                "guard_absent_sources":absent,"guard_single_sources":single,"guard_multi_sources":multi,
                "selected":expected["hits"].as_array().unwrap().len(),
                "baseline":stats(before),"optimized":stats(after)}));
        }
        tx.commit().unwrap();
    }
    println!(
        "RAG_GUARD_INDEX_COMPARISON={}",
        json!({"pairs":31,"warmups":2,"cases":cases})
    );
}
