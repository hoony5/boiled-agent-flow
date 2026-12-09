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
        let cost = cost(&chosen)?;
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
    let stages: [(&str, fn(&Sample) -> Duration); 7] = [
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
