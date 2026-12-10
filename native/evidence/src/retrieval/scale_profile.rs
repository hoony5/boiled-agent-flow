//! Guard metadata properties and opt-in file-boundary profiling.
use super::*;
use std::{fs::File, io::Read, time::Instant};

proptest::proptest! {
    #[test]
    fn sorted_guard_route_matches_linear_oracle(
        values in proptest::collection::vec(
            proptest::prop_oneof![
                5 => -30i64..31,
                1 => proptest::prelude::any::<i64>()
            ], 0..100),
        query in proptest::option::of(proptest::prop_oneof![
            5 => -30i64..31,
            1 => proptest::prelude::any::<i64>()
        ]),
        excluded in 0usize..101,
    ) {
        let id = format!("g{excluded}");
        let mut rows: Vec<_> = values.into_iter().enumerate()
            .map(|(i,line)| GuardMeta { id:format!("g{i}"),line }).collect();
        rows.sort_unstable_by_key(|r|r.line);
        let eligible: Vec<_> = rows.iter().enumerate().filter(|(_,r)|r.id!=id).collect();
        // Independent exhaustive oracle. Reject every non-representable
        // eligible distance rather than relying on ordered endpoints.
        let expected = if eligible.is_empty() {
            (0,0)
        } else if let Some(q) = query {
            let distances: Option<Vec<_>> = eligible.into_iter()
                .map(|(i,r)|r.line.checked_sub(q).and_then(i64::checked_abs).map(|d|(d,i)))
                .collect();
            if let Some(mut distances)=distances {
                distances.sort_unstable();
                if distances.len()>1 && distances[0].0==distances[1].0 {
                    (2,0)
                } else {
                    (1,distances[0].1)
                }
            } else {
                (2,0)
            }
        } else {
            (2,0)
        };
        let actual=match guard_route(&rows,&id,query) {
            GuardRoute::Missing=>(0,0),
            GuardRoute::Unique(i)=>(1,i),
            GuardRoute::Sql=>(2,0),
        };
        proptest::prop_assert_eq!(actual,expected);
    }
}

fn sql_fixture() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../../schema.sql"))
        .unwrap();
    conn.execute(
        "INSERT INTO source_documents VALUES (1,'owner','path','skill','pin',1,'','test','{}')",
        [],
    )
    .unwrap();
    conn
}
fn insert_guard(conn: &Connection, id: &str, ordinal: usize, line: impl rusqlite::ToSql) {
    conn.execute(
        "INSERT INTO source_chunks VALUES (?1,1,?2,'[]',?3,?3,0,1,0,1,'pin','x','{}')",
        rusqlite::params![id, ordinal as i64, line],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO chunk_facets VALUES (?1,'constraint','{}')",
        [id],
    )
    .unwrap();
}
fn hit(line: i64) -> Value {
    json!({"source_id":1,"chunk_id":"body","start_line":line,"skill_name":"owner",
        "content":"body","retrieval_score":10,"facets":{"procedure":true}})
}

#[test]
fn unique_guard_moves_to_context_and_releases_decoded_value() {
    let conn = sql_fixture();
    insert_guard(&conn, "left", 0, 10i64);
    insert_guard(&conn, "right", 1, 20i64);
    let rows = vec![hit(11), hit(12), hit(19), hit(15)];
    let mut index = GuardIndex::load(&conn, &rows, &[0, 1, 2, 3]).unwrap();
    let original = nearest_guard(&conn, &rows[0]).unwrap().unwrap();
    let first = index.nearest(&conn, &rows[0]).unwrap().unwrap();
    assert_eq!(first.as_ref(), &original);
    let moved = first.into_owned();
    assert_eq!(moved, original);
    assert!(matches!(
        index.decoded.get(&(1, 0)),
        Some(GuardState::Consumed)
    ));
    // This state is entered only when the guard has been included in or is
    // already present in Context. Repeated unique choices need no value.
    assert!(index.nearest(&conn, &rows[1]).unwrap().is_none());
    let expected = nearest_guard(&conn, &rows[2]).unwrap();
    assert_eq!(
        index
            .nearest(&conn, &rows[2])
            .unwrap()
            .map(|v| v.as_ref().clone()),
        expected
    );
    // A tied distance is intentionally resolved by the original SQL.
    assert_eq!(
        index
            .nearest(&conn, &rows[3])
            .unwrap()
            .map(|v| v.as_ref().clone()),
        nearest_guard(&conn, &rows[3]).unwrap()
    );
}

#[test]
fn guard_metadata_limit_and_malformed_rows_fall_back() {
    let mut conn = sql_fixture();
    {
        let tx = conn.transaction().unwrap();
        for i in 0..=GUARD_METADATA_LIMIT {
            insert_guard(&tx, &format!("g{i}"), i, i as i64);
        }
        tx.commit().unwrap();
    }
    let rows = vec![hit(30)];
    assert_eq!(
        GuardIndex::load(&conn, &rows, &[0]).err().as_deref(),
        Some("rag_guard_metadata_limit")
    );
    // A tiny budget exercises selection and decoding without needing a
    // real source file. Compare the exact legacy selection path.
    let old = assemble_inner(&conn, rows.clone(), 1, &[], false).unwrap();
    let new = assemble_inner(&conn, rows, 1, &[], true).unwrap();
    assert_eq!(
        serde_json::to_value(old).unwrap(),
        serde_json::to_value(new).unwrap()
    );

    for malformed_id in [false, true] {
        let conn = sql_fixture();
        let id = if malformed_id {
            "x".repeat(129)
        } else {
            "bad".into()
        };
        if malformed_id {
            insert_guard(&conn, &id, 0, 0i64);
        } else {
            insert_guard(&conn, &id, 0, "not-an-integer");
        }
        let rows = vec![hit(0)];
        assert!(GuardIndex::load(&conn, &rows, &[0]).is_err());
        let old = assemble_inner(&conn, rows.clone(), 1, &[], false)
            .map(|v| serde_json::to_value(v).unwrap());
        let new =
            assemble_inner(&conn, rows, 1, &[], true).map(|v| serde_json::to_value(v).unwrap());
        assert_eq!(old, new);
    }
}

fn stats(mut v: Vec<f64>) -> Value {
    v.sort_by(f64::total_cmp);
    json!({"p50_ms":v[v.len()/2],"p95_ms":v[(v.len()*95).div_ceil(100)-1],"samples_ms":v})
}

// Diagnostic only: observe the same operations as bounded source reading,
// then compare bytes against the actual unmodified production verifier.
// Do not use these independently-timed operations to authorize a file.
#[test]
#[ignore = "manual file path, metadata and identity substage profile"]
fn rag_file_boundary_profile() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("source.md");
    let root = absolute(d.path()).unwrap();
    let roots = Roots::new(&[d.path().to_owned()]).unwrap();
    let labels = [
        "canonicalize_and_root",
        "initial_path_checks",
        "open",
        "before_metadata",
        "before_identity",
        "bounded_read",
        "after_metadata",
        "after_identity",
        "final_path_and_identity",
        "source_sha",
        "diagnostic_total",
        "production_verified_read",
    ];
    let mut cases = Vec::new();
    for size in [1024, 90_000] {
        let expected = vec![b'x'; size];
        std::fs::write(&path, &expected).unwrap();
        let pin = sha(&expected);
        let mut samples: [Vec<f64>; 12] = Default::default();
        for i in 0..33 {
            let mut timings = [0.0; 12];
            // Alternate the production and instrumented arms to reduce
            // systematic warm-cache/host-load bias.
            for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                if arm == 0 {
                    let total = Instant::now();
                    let t = Instant::now();
                    let canonical = absolute(&path).unwrap();
                    assert!(canonical.starts_with(&root));
                    timings[0] = t.elapsed().as_secs_f64() * 1000.0;
                    let t = Instant::now();
                    assert!(!linked(&path).unwrap() && path.is_file());
                    timings[1] = t.elapsed().as_secs_f64() * 1000.0;
                    let t = Instant::now();
                    let mut file = File::open(&path).unwrap();
                    timings[2] = t.elapsed().as_secs_f64() * 1000.0;
                    let t = Instant::now();
                    let before = file.metadata().unwrap();
                    assert!(before.is_file() && before.len() <= 96_000);
                    timings[3] = t.elapsed().as_secs_f64() * 1000.0;
                    let t = Instant::now();
                    let before_id = crate::common::identity(&file).unwrap();
                    timings[4] = t.elapsed().as_secs_f64() * 1000.0;
                    let t = Instant::now();
                    let mut raw = Vec::with_capacity(before.len() as usize);
                    (&mut file).take(96_001).read_to_end(&mut raw).unwrap();
                    timings[5] = t.elapsed().as_secs_f64() * 1000.0;
                    let t = Instant::now();
                    let after = file.metadata().unwrap();
                    assert_eq!(raw.len() as u64, before.len());
                    assert_eq!(before.len(), after.len());
                    assert_eq!(before.modified().ok(), after.modified().ok());
                    timings[6] = t.elapsed().as_secs_f64() * 1000.0;
                    let t = Instant::now();
                    assert_eq!(before_id, crate::common::identity(&file).unwrap());
                    timings[7] = t.elapsed().as_secs_f64() * 1000.0;
                    let t = Instant::now();
                    assert!(!linked(&path).unwrap());
                    assert_eq!(
                        before_id,
                        crate::common::identity(&File::open(&path).unwrap()).unwrap()
                    );
                    timings[8] = t.elapsed().as_secs_f64() * 1000.0;
                    let t = Instant::now();
                    assert_eq!(sha(&raw), pin);
                    timings[9] = t.elapsed().as_secs_f64() * 1000.0;
                    timings[10] = total.elapsed().as_secs_f64() * 1000.0;
                    assert_eq!(raw, expected);
                } else {
                    let t = Instant::now();
                    let raw = source_verified_guarded(&path, &pin, &roots).unwrap();
                    timings[11] = t.elapsed().as_secs_f64() * 1000.0;
                    assert_eq!(raw, expected);
                }
            }
            if i >= 2 {
                for (out, value) in samples.iter_mut().zip(timings) {
                    out.push(value);
                }
            }
        }
        let stages: serde_json::Map<_, _> = labels
            .into_iter()
            .zip(samples)
            .map(|(name, values)| (name.into(), stats(values)))
            .collect();
        cases.push(json!({"bytes":size,"stages":stages}));
    }
    println!(
        "RAG_FILE_BOUNDARY_PROFILE={}",
        json!({"warmups":2,"pairs":31,"cases":cases})
    );
}
