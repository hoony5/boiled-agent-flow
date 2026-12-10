//! Manual FTS5 query/physical-layout experiment. No changes to production schema.
use boiled_evidence_core::retrieval;
use rusqlite::{params, params_from_iter, Connection};
use serde_json::{json, Value};
use std::{hint::black_box, time::Instant};

const COLUMNS: &str = "c.chunk_id,c.source_id,c.heading_path_json,c.start_line,c.end_line,c.start_char,c.end_char,c.start_byte,c.end_byte,c.content_sha256,c.content,c.facets_json,s.skill_name,s.source_path,s.source_sha256,s.kind,s.description";

fn stats(mut samples: Vec<f64>) -> Value {
    samples.sort_by(f64::total_cmp);
    json!({"p50_ms":samples[samples.len()/2],"p95_ms":samples[(samples.len()*95).div_ceil(100)-1],"samples_ms":samples})
}

fn populate(conn: &mut Connection, sources: usize, chunks: usize) {
    conn.execute_batch(include_str!("../schema.sql")).unwrap();
    let tx = conn.transaction().unwrap();
    {
        let mut doc=tx.prepare("INSERT INTO source_documents VALUES (?1,?2,?3,'skill',?4,4096,'transaction recovery','test','{}')").unwrap();
        let mut chunk=tx.prepare("INSERT INTO source_chunks VALUES (?1,?2,?3,'[\"Procedure\"]',?3,?3,0,1,0,1,?4,?5,?6)").unwrap();
        let mut fts = tx
            .prepare("INSERT INTO chunk_fts VALUES (?,?,?,?,?,?)")
            .unwrap();
        let mut facet = tx
            .prepare("INSERT INTO chunk_facets VALUES (?,?,?)")
            .unwrap();
        let pin = "0".repeat(64);
        for source in 0..sources {
            let id = (source + 1) as i64;
            let owner = format!("owner-{:04}", source % 128);
            doc.execute(params![id, owner, format!("synthetic-{source}.md"), pin])
                .unwrap();
            for ordinal in 0..chunks {
                let n = source * chunks + ordinal;
                let key = format!("chunk-{n:09}");
                let text = match n % 7 {
                    0 => "Verify transaction rollback snapshot recovery artifact evidence. "
                        .repeat(8),
                    1 => "Run transaction rollback. Preserve the snapshot and artifact. ".repeat(4),
                    2 => "Verify transaction rollback. ".repeat(3),
                    3 => "Unrelated networking and graphics procedure. ".repeat(4),
                    _ => "Verify transaction rollback snapshot recovery artifact evidence. "
                        .repeat(4),
                };
                let dimension = if n % 3 == 0 {
                    "constraint"
                } else {
                    "procedure"
                };
                let facets = json!({dimension:[]}).to_string();
                chunk
                    .execute(params![key, id, ordinal as i64, pin, text, facets])
                    .unwrap();
                fts.execute(params![
                    key,
                    owner,
                    "transaction recovery",
                    "Procedure",
                    dimension,
                    text
                ])
                .unwrap();
                facet.execute(params![key, dimension, "[]"]).unwrap();
            }
        }
    }
    tx.commit().unwrap();
}

#[derive(Clone)]
struct Query {
    name: &'static str,
    tokens: Vec<String>,
    owners: Vec<String>,
    dims: Vec<String>,
    limit: usize,
}
fn query_sql(q: &Query, variant: usize) -> (String, Vec<rusqlite::types::Value>) {
    let placeholders = |n: usize| vec!["?"; n].join(",");
    let mut from=" FROM chunk_fts JOIN source_chunks c ON c.chunk_id=chunk_fts.chunk_id JOIN source_documents s ON s.id=c.source_id WHERE chunk_fts MATCH ? ".to_string();
    if variant == 2 {
        from.push_str("AND chunk_fts.rank MATCH 'bm25(0,3,2,2,1,1)' ");
    }
    if !q.dims.is_empty() {
        from.push_str(&format!("AND EXISTS (SELECT 1 FROM chunk_facets f WHERE f.chunk_id=c.chunk_id AND f.dimension IN ({})) ",placeholders(q.dims.len())));
    }
    if !q.owners.is_empty() {
        from.push_str(&format!(
            "AND s.skill_name IN ({}) ",
            placeholders(q.owners.len())
        ));
    }
    let sql=match variant {
        0=>format!("SELECT {COLUMNS},bm25(chunk_fts,0,3,2,2,1,1) AS rank {from} ORDER BY rank LIMIT ?"),
        1=>format!("WITH winners AS MATERIALIZED (SELECT c.rowid AS chunk_row,bm25(chunk_fts,0,3,2,2,1,1) AS score {from} ORDER BY score LIMIT ?) SELECT {COLUMNS},w.score FROM winners w CROSS JOIN source_chunks c ON c.rowid=w.chunk_row CROSS JOIN source_documents s ON s.id=c.source_id"),
        2=>format!("SELECT {COLUMNS},chunk_fts.rank {from} ORDER BY chunk_fts.rank LIMIT ?"),
        _=>unreachable!(),
    };
    let m = q
        .tokens
        .iter()
        .map(|t| format!("\"{}\"", t.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" OR ");
    let mut args = vec![rusqlite::types::Value::Text(m)];
    args.extend(
        q.dims
            .iter()
            .chain(&q.owners)
            .cloned()
            .map(rusqlite::types::Value::Text),
    );
    args.push(rusqlite::types::Value::Integer(q.limit as i64));
    (sql, args)
}
fn read(
    conn: &Connection,
    sql: &str,
    args: &[rusqlite::types::Value],
) -> Vec<(String, u64, String)> {
    let mut stmt = conn.prepare_cached(sql).unwrap();
    let mut rows = stmt.query(params_from_iter(args)).unwrap();
    let mut out = Vec::new();
    while let Some(row) = rows.next().unwrap() {
        // Exercise all returned column accesses, not only the rank key.
        for i in 0..18 {
            black_box(row.get_ref(i).unwrap());
        }
        let id: String = row.get(0).unwrap();
        let score: f64 = row.get(17).unwrap();
        let content: String = row.get(10).unwrap();
        out.push((id, score.to_bits(), content));
    }
    out
}
fn plan(conn: &Connection, sql: &str, args: &[rusqlite::types::Value]) -> Vec<String> {
    let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
    stmt.query_map(params_from_iter(args), |row| row.get(3))
        .unwrap()
        .map(|v| v.unwrap())
        .collect()
}
fn layout(conn: &Connection) -> Value {
    let page: i64 = conn
        .query_row("PRAGMA page_size", [], |r| r.get(0))
        .unwrap();
    let count: i64 = conn
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap();
    let free: i64 = conn
        .query_row("PRAGMA freelist_count", [], |r| r.get(0))
        .unwrap();
    let segments: i64 = conn
        .query_row("SELECT count(DISTINCT segid) FROM chunk_fts_idx", [], |r| {
            r.get(0)
        })
        .unwrap();
    let objects = conn
        .prepare("SELECT name,sum(pgsize) FROM dbstat GROUP BY name ORDER BY name")
        .and_then(|mut s| {
            s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .ok();
    json!({"page_size":page,"pages":count,"free_pages":free,"live_bytes":page*(count-free),"fts_segments":segments,"objects":objects})
}
fn queries() -> Vec<Query> {
    let broad = vec![
        "verify".into(),
        "transaction".into(),
        "rollback".into(),
        "snapshot".into(),
        "recovery".into(),
        "artifact".into(),
        "evidence".into(),
    ];
    vec![
        Query {
            name: "broad",
            tokens: broad.clone(),
            owners: vec![],
            dims: vec![],
            limit: 256,
        },
        Query {
            name: "owner_filtered",
            tokens: broad.clone(),
            owners: (0..16).map(|i| format!("owner-{:04}", i * 8)).collect(),
            dims: vec![],
            limit: 256,
        },
        Query {
            name: "dimension_filtered",
            tokens: broad.clone(),
            owners: vec![],
            dims: vec!["constraint".into()],
            limit: 256,
        },
        Query {
            name: "both",
            tokens: broad,
            owners: vec!["owner-0001".into(), "owner-0011".into()],
            dims: vec!["procedure".into()],
            limit: 256,
        },
        Query {
            name: "ties_limit_1",
            tokens: vec!["verify transaction".into()],
            owners: vec![],
            dims: vec![],
            limit: 1,
        },
        Query {
            name: "rare_or_missing",
            tokens: vec!["graphics".into(), "nonexistent".into()],
            owners: vec![],
            dims: vec![],
            limit: 64,
        },
    ]
}
fn million_scale() -> Value {
    let d = tempfile::tempdir().unwrap();
    let db = d.path().join("million.sqlite3");
    let mut conn = Connection::open(&db).unwrap();
    let t = Instant::now();
    populate(&mut conn, 50_000, 20);
    let build_ms = t.elapsed().as_secs_f64() * 1000.0;
    let before = layout(&conn);
    let mut cases = Vec::new();
    for query in queries()
        .into_iter()
        .filter(|q| matches!(q.name, "broad" | "both" | "rare_or_missing"))
    {
        let variants = [query_sql(&query, 0), query_sql(&query, 2)];
        let expected = read(&conn, &variants[0].0, &variants[0].1);
        let mut times: [Vec<f64>; 2] = Default::default();
        let mut exact = true;
        for i in 0..3 {
            for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                let t = Instant::now();
                let actual = read(&conn, &variants[arm].0, &variants[arm].1);
                let elapsed = t.elapsed().as_secs_f64() * 1000.0;
                exact &= actual == expected;
                times[arm].push(elapsed);
            }
        }
        let [legacy, rank] = times;
        cases.push(
            json!({"query":query.name,"count":expected.len(),"rank_exact":exact,
            "legacy":stats(legacy),"rank_match":stats(rank),
            "plans":variants.iter().map(|(s,a)|plan(&conn,s,a)).collect::<Vec<_>>() }),
        );
    }
    json!({"kind":"synthetic_million_fts","sources":50_000,"chunks":1_000_000,
        "build_ms":build_ms,"layout":before,"pairs":3,
        "scope":"SQLite-only synthetic rows; no guarded file ingestion or end-to-end retrieval",
        "cases":cases})
}

fn external_content_probe() -> Value {
    let d = tempfile::tempdir().unwrap();
    let db = d.path().join("external.sqlite3");
    let mut conn = Connection::open(&db).unwrap();
    populate(&mut conn, 500, 20);
    let before = layout(&conn);
    let qs = queries();
    let expected: Vec<_> = qs
        .iter()
        .map(|q| {
            let (sql, args) = query_sql(q, 0);
            read(&conn, &sql, &args)
        })
        .collect();
    // Preserve the exact six-column FTS projection in a small auxiliary
    // table plus a view over canonical chunk/document rows. Real migration
    // would also need stable rowid mapping and compatible index versions.
    conn.execute_batch("CREATE TABLE projection(rowid INTEGER PRIMARY KEY,chunk_id TEXT NOT NULL UNIQUE,heading TEXT NOT NULL,facets TEXT NOT NULL);
        INSERT INTO projection SELECT rowid,chunk_id,heading,facets FROM chunk_fts;
        CREATE VIEW fts_projection AS SELECT p.rowid,p.chunk_id,s.skill_name,s.description,p.heading,p.facets,c.content
        FROM projection p JOIN source_chunks c ON c.chunk_id=p.chunk_id JOIN source_documents s ON s.id=c.source_id;
        CREATE VIRTUAL TABLE external_fts USING fts5(chunk_id UNINDEXED,skill_name,description,heading,facets,content,
            content='fts_projection',content_rowid='rowid',tokenize='unicode61 remove_diacritics 2');").unwrap();
    let t = Instant::now();
    conn.execute(
        "INSERT INTO external_fts(external_fts) VALUES ('rebuild')",
        [],
    )
    .unwrap();
    let external_build_ms = t.elapsed().as_secs_f64() * 1000.0;
    let mismatch:i64=conn.query_row("SELECT (SELECT count(*) FROM (SELECT * FROM chunk_fts EXCEPT SELECT * FROM external_fts))+(SELECT count(*) FROM (SELECT * FROM external_fts EXCEPT SELECT * FROM chunk_fts))",[],|r|r.get(0)).unwrap();
    let mut cases = Vec::new();
    for (q, expected) in qs.iter().zip(expected) {
        let (legacy, args) = query_sql(q, 0);
        let external = legacy.replace("chunk_fts", "external_fts");
        let mut times: [Vec<f64>; 2] = Default::default();
        let mut exact = true;
        for i in 0..7 {
            for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                let t = Instant::now();
                let actual = read(&conn, [&legacy, &external][arm], &args);
                let elapsed = t.elapsed().as_secs_f64() * 1000.0;
                exact &= actual == expected;
                if i >= 2 {
                    times[arm].push(elapsed);
                }
            }
        }
        let [legacy, external] = times;
        cases.push(json!({"query":q.name,"exact":exact,"legacy":stats(legacy),"external_content":stats(external)}));
    }
    // Remove the old physical index only inside the temporary experiment.
    conn.execute("DROP TABLE chunk_fts", []).unwrap();
    conn.execute_batch("VACUUM").unwrap();
    let page: i64 = conn
        .query_row("PRAGMA page_size", [], |r| r.get(0))
        .unwrap();
    let pages: i64 = conn
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap();
    json!({"kind":"synthetic_external_content_fts","sources":500,"chunks":10_000,
        "before":before,"after_bytes":page*pages,"external_rebuild_ms":external_build_ms,
        "projection_mismatch_rows":mismatch,"cases":cases,
        "scope":"isolated synthetic prototype, not a production index migration"})
}

fn incremental_floor() -> Value {
    let d = tempfile::tempdir().unwrap();
    let source = d.path().join("original.db");
    let mut conn = Connection::open(&source).unwrap();
    populate(&mut conn, 5000, 20);
    conn.close().unwrap();
    fn replace_source(conn: &mut Connection) {
        let tx = conn.transaction().unwrap();
        let pin = "1".repeat(64);
        tx.execute(
            "UPDATE source_documents SET source_sha256=? WHERE id=1",
            [&pin],
        )
        .unwrap();
        for ordinal in 0..20 {
            let old = format!("chunk-{ordinal:09}");
            let new = format!("changed-{ordinal:09}");
            let text =
                format!("Verify transaction rollback changed source {ordinal}. Preserve evidence.");
            let rowid: i64 = tx
                .query_row(
                    "SELECT rowid FROM chunk_fts WHERE chunk_id=?",
                    [&old],
                    |r| r.get(0),
                )
                .unwrap();
            tx.execute("DELETE FROM chunk_facets WHERE chunk_id=?", [&old])
                .unwrap();
            tx.execute("DELETE FROM chunk_fts WHERE rowid=?", [rowid])
                .unwrap();
            tx.execute(
                "UPDATE source_chunks SET chunk_id=?,content_sha256=?,content=? WHERE chunk_id=?",
                params![new, pin, text, old],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO chunk_facets VALUES (?,'procedure','[]')",
                [&new],
            )
            .unwrap();
            tx.execute("INSERT INTO chunk_fts(rowid,chunk_id,skill_name,description,heading,facets,content) VALUES (?,?,'owner-0000','transaction recovery','Procedure','procedure',?)",
                params![rowid,new,text]).unwrap();
        }
        tx.commit().unwrap();
        let ok: String = conn
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ok, "ok");
        assert_eq!(
            conn.prepare("PRAGMA foreign_key_check")
                .unwrap()
                .query([])
                .unwrap()
                .next()
                .unwrap()
                .is_none(),
            true
        );
    }
    let mut times: [Vec<f64>; 2] = Default::default();
    let last_paths = [d.path().join("full.db"), d.path().join("copied.db")];
    for i in 0..3 {
        for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
            let path = &last_paths[arm];
            if path.exists() {
                std::fs::remove_file(path).unwrap();
            }
            let t = Instant::now();
            if arm == 1 {
                std::fs::copy(&source, path).unwrap();
            }
            let mut conn = Connection::open(path).unwrap();
            conn.execute_batch("PRAGMA foreign_keys=ON").unwrap();
            if arm == 0 {
                populate(&mut conn, 5000, 20);
            }
            replace_source(&mut conn);
            conn.close().unwrap();
            times[arm].push(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    let full = Connection::open(&last_paths[0]).unwrap();
    let copied = Connection::open(&last_paths[1]).unwrap();
    let mut exact = true;
    for q in queries() {
        let (sql, args) = query_sql(&q, 0);
        exact &= read(&full, &sql, &args) == read(&copied, &sql, &args);
    }
    // Compare both directions of the logical table differences on the
    // synthetic fixture. No trust in prior production index data is implied.
    full.execute(
        "ATTACH DATABASE ? AS changed_copy",
        [last_paths[1].to_string_lossy().as_ref()],
    )
    .unwrap();
    let mut differences = serde_json::Map::new();
    for table in [
        "source_documents",
        "source_chunks",
        "chunk_facets",
        "chunk_relations",
        "chunk_fts",
        "index_metadata",
    ] {
        let sql=format!("SELECT (SELECT count(*) FROM (SELECT * FROM main.{table} EXCEPT SELECT * FROM changed_copy.{table}))+(SELECT count(*) FROM (SELECT * FROM changed_copy.{table} EXCEPT SELECT * FROM main.{table}))");
        let n: i64 = full.query_row(&sql, [], |r| r.get(0)).unwrap();
        differences.insert(table.into(), json!(n));
    }
    let [full_time, copy_time] = times;
    json!({"kind":"synthetic_incremental_lower_bound","sources":5000,"chunks":100000,
        "changed_sources":1,"changed_chunks":20,"pairs":3,"full_rebuild_then_patch":stats(full_time),
        "copy_then_patch":stats(copy_time),"exact_queries":exact,"logical_differences":differences,
        "scope":"SQL-only copy and rewrite with integrity checks; no guarded source verification, source parsing or real incremental API"})
}

// Experimental v2 contract: the canonical chunk rowid is the FTS rowid.
// The existing v1 schema and query remain untouched.
fn rowid_v2_probe() -> Value {
    let d = tempfile::tempdir().unwrap();
    let db = d.path().join("rowid-v2.db");
    let mut conn = Connection::open(&db).unwrap();
    populate(&mut conn, 5000, 20);
    let original = layout(&conn);
    let t = Instant::now();
    conn.execute_batch("CREATE TABLE v2_projection(rowid INTEGER PRIMARY KEY,heading TEXT NOT NULL,facets TEXT NOT NULL);
        INSERT INTO v2_projection SELECT c.rowid,f.heading,f.facets FROM chunk_fts f JOIN source_chunks c ON c.chunk_id=f.chunk_id;
        CREATE VIEW v2_content AS SELECT c.rowid,c.chunk_id,s.skill_name,s.description,p.heading,p.facets,c.content
        FROM source_chunks c JOIN source_documents s ON s.id=c.source_id JOIN v2_projection p ON p.rowid=c.rowid;
        CREATE VIRTUAL TABLE v2_fts USING fts5(chunk_id UNINDEXED,skill_name,description,heading,facets,content,
        content='v2_content',content_rowid='rowid',tokenize='unicode61 remove_diacritics 2');").unwrap();
    conn.execute("INSERT INTO v2_fts(v2_fts) VALUES ('rebuild')", [])
        .unwrap();
    conn.execute(
        "INSERT INTO v2_fts(v2_fts,rank) VALUES ('integrity-check',1)",
        [],
    )
    .unwrap();
    let rebuild_ms = t.elapsed().as_secs_f64() * 1000.0;
    let diff:i64=conn.query_row("SELECT (SELECT count(*) FROM (SELECT * FROM chunk_fts EXCEPT SELECT * FROM v2_fts))+(SELECT count(*) FROM (SELECT * FROM v2_fts EXCEPT SELECT * FROM chunk_fts))",[],|r|r.get(0)).unwrap();
    assert_eq!(diff, 0);
    let mappings:i64=conn.query_row("SELECT count(*) FROM chunk_fts f JOIN source_chunks c ON c.chunk_id=f.chunk_id WHERE f.rowid<>c.rowid",[],|r|r.get(0)).unwrap();
    assert_eq!(mappings, 0);
    let mut cases = Vec::new();
    for q in queries() {
        let (legacy, args) = query_sql(&q, 0);
        let stable_v1 = legacy.replace(
            "ORDER BY rank LIMIT ?",
            "ORDER BY rank,chunk_fts.rowid LIMIT ?",
        );
        let direct = stable_v1
            .replace("c.chunk_id=chunk_fts.chunk_id", "c.rowid=chunk_fts.rowid")
            .replace("chunk_fts", "v2_fts");
        let expected = read(&conn, &stable_v1, &args);
        let legacy_exact = read(&conn, &legacy, &args) == expected;
        let mut times: [Vec<f64>; 3] = Default::default();
        let mut visited = Vec::new();
        for i in 0..9 {
            for arm in if i % 2 == 0 { [0, 1, 2] } else { [2, 1, 0] } {
                let t = Instant::now();
                let (actual, scanned) = match arm {
                    0 => (read(&conn, &stable_v1, &args), 0),
                    1 => (read(&conn, &direct, &args), 0),
                    _ => stable_rank_stream(&conn, &q),
                };
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(actual, expected);
                if i >= 2 {
                    times[arm].push(ms);
                    if arm == 2 {
                        visited.push(scanned);
                    }
                }
            }
        }
        let [before, direct_times, stream] = times;
        cases.push(json!({"query":q.name,"limit":q.limit,"returned":expected.len(),"v1_implicit_tie_matches_explicit":legacy_exact,
            "stable_v1":stats(before),"direct_v2":stats(direct_times),"rank_stream_v2":stats(stream),
            "rank_stream_visited":visited,"stable_v1_plan":plan(&conn,&stable_v1,&args),"direct_v2_plan":plan(&conn,&direct,&args)}));
    }
    conn.execute("DROP TABLE chunk_fts", []).unwrap();
    conn.execute_batch("VACUUM").unwrap();
    let size = db.metadata().unwrap().len();
    json!({"kind":"external_content_rowid_v2_prototype","sources":5000,"chunks":100000,
        "original":original,"compact_v2_bytes":size,"projection_difference_rows":diff,
        "rowid_mapping_differences":mappings,"external_integrity_check":"passed","rebuild_and_check_ms":rebuild_ms,
        "pairs":7,"warmups":2,"cases":cases,"production_schema_changed":false})
}

#[derive(Clone, Copy, Debug)]
struct RankKey {
    score: f64,
    rowid: i64,
}
impl PartialEq for RankKey {
    fn eq(&self, other: &Self) -> bool {
        self.score == other.score && self.rowid == other.rowid
    }
}
impl Eq for RankKey {}
impl PartialOrd for RankKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for RankKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.score
            .partial_cmp(&other.score)
            .unwrap()
            .then(self.rowid.cmp(&other.rowid))
    }
}

// FTS rank may emit equal scores in an unspecified order. Consume the
// entire boundary tie group, retaining at most K (score,rowid) keys. The
// explicitly ordered v2 SQL is the independent oracle, not the implicit
// v1 tie behavior. The SQLite rank sort itself is not memory-bounded by K.
fn stable_rank_stream(conn: &Connection, q: &Query) -> (Vec<(String, u64, String)>, usize) {
    use std::collections::BinaryHeap;
    let (sql, mut args) = query_sql(q, 2);
    args.pop();
    let sql = sql
        .replace(
            &format!("{COLUMNS},chunk_fts.rank"),
            "c.rowid,chunk_fts.rank",
        )
        .replace("c.chunk_id=chunk_fts.chunk_id", "c.rowid=chunk_fts.rowid")
        .replace("chunk_fts", "v2_fts")
        .replace(" LIMIT ?", "");
    let mut statement = conn.prepare_cached(&sql).unwrap();
    let mut rows = statement.query(params_from_iter(&args)).unwrap();
    let mut winners: BinaryHeap<RankKey> = BinaryHeap::with_capacity(q.limit);
    let mut count = 0;
    let mut prior = f64::NEG_INFINITY;
    while let Some(row) = rows.next().unwrap() {
        let key = RankKey {
            rowid: row.get(0).unwrap(),
            score: row.get(1).unwrap(),
        };
        assert!(key.score.is_finite() && key.score >= prior);
        prior = key.score;
        count += 1;
        if winners.len() < q.limit {
            winners.push(key);
        } else {
            let worst = *winners.peek().unwrap();
            if key.score > worst.score {
                break;
            }
            if key < worst {
                *winners.peek_mut().unwrap() = key;
            }
        }
    }
    drop(rows);
    drop(statement);
    let query=format!("SELECT {COLUMNS},? FROM source_chunks c JOIN source_documents s ON s.id=c.source_id WHERE c.rowid=?");
    let mut stmt = conn.prepare_cached(&query).unwrap();
    let out = winners
        .into_sorted_vec()
        .into_iter()
        .map(|key| {
            stmt.query_row(params![key.score, key.rowid], |row| {
                for i in 0..18 {
                    black_box(row.get_ref(i)?);
                }
                let score: f64 = row.get(17)?;
                Ok((row.get(0)?, score.to_bits(), row.get(10)?))
            })
            .unwrap()
        })
        .collect();
    (out, count)
}

fn main() {
    if let Some(mode) = std::env::args().nth(1) {
        let report = match mode.as_str() {
            "--million" => Some(million_scale()),
            "--external" => Some(external_content_probe()),
            "--incremental" => Some(incremental_floor()),
            "--rowid-v2" => Some(rowid_v2_probe()),
            _ => None,
        };
        if let Some(report) = report {
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            return;
        }
    }
    let d = tempfile::tempdir().unwrap();
    let sizes: Vec<usize> = std::env::args()
        .skip(1)
        .map(|v| v.parse().unwrap())
        .collect();
    let sizes = if sizes.is_empty() {
        vec![2_000, 100_000]
    } else {
        sizes
    };
    let mut reports = Vec::new();
    for n in sizes {
        let db = d.path().join(format!("index-{n}.db"));
        let mut conn = Connection::open(&db).unwrap();
        let started = Instant::now();
        populate(&mut conn, n.div_ceil(20), 20);
        let build_ms = started.elapsed().as_secs_f64() * 1000.0;
        let physical_before = layout(&conn);
        let qs = queries();
        let mut results = Vec::new();
        for q in &qs {
            let variants: Vec<_> = (0..3).map(|v| query_sql(q, v)).collect();
            let expected = read(&conn, &variants[0].0, &variants[0].1);
            let direct =
                retrieval::candidates(&conn, &q.tokens, &q.owners, &q.dims, q.limit).unwrap();
            assert_eq!(
                expected.iter().map(|v| &v.0).collect::<Vec<_>>(),
                direct
                    .iter()
                    .map(|v| v["chunk_id"].as_str().unwrap())
                    .collect::<Vec<_>>()
            );
            let mut times: [Vec<f64>; 3] = Default::default();
            let mut same = [true; 3];
            for i in 0..9 {
                for arm in if i % 2 == 0 { [0, 1, 2] } else { [2, 1, 0] } {
                    let t = Instant::now();
                    let actual = read(&conn, &variants[arm].0, &variants[arm].1);
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    same[arm] &= actual == expected;
                    if i >= 2 {
                        times[arm].push(ms);
                    }
                }
            }
            let plans: Vec<_> = variants.iter().map(|(s, a)| plan(&conn, s, a)).collect();
            results.push(json!({"query":q.name,"count":expected.len(),"exact":same,"times":times.map(stats),"plans":plans}));
        }
        // Physical compaction is not assumed to preserve result ordering.
        let before: Vec<_> = qs
            .iter()
            .map(|q| retrieval::candidates(&conn, &q.tokens, &q.owners, &q.dims, q.limit).unwrap())
            .collect();
        let t = Instant::now();
        conn.execute("INSERT INTO chunk_fts(chunk_fts) VALUES ('optimize')", [])
            .unwrap();
        let optimize_ms = t.elapsed().as_secs_f64() * 1000.0;
        let compact = layout(&conn);
        let mut optimized = Vec::new();
        for (q, expected) in qs.iter().zip(before) {
            let mut times = Vec::new();
            let mut exact = true;
            for i in 0..9 {
                let t = Instant::now();
                let actual =
                    retrieval::candidates(&conn, &q.tokens, &q.owners, &q.dims, q.limit).unwrap();
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                exact &= actual == expected;
                if i >= 2 {
                    times.push(ms);
                }
            }
            optimized.push(json!({"query":q.name,"exact":exact,"time":stats(times)}));
        }
        let before_drop = layout(&conn);
        conn.execute("DROP INDEX idx_chunk_source", []).unwrap();
        let after_drop = layout(&conn);
        let t = Instant::now();
        conn.execute_batch("VACUUM").unwrap();
        let vacuum_ms = t.elapsed().as_secs_f64() * 1000.0;
        let final_layout = layout(&conn);
        reports.push(json!({"chunks":n.div_ceil(20)*20,"build_ms":build_ms,"layout_before":physical_before,
            "query_variants":results,"optimize_ms":optimize_ms,"optimized":optimized,"layout_optimized":compact,
            "layout_before_drop":before_drop,"layout_after_drop":after_drop,"vacuum_ms":vacuum_ms,"layout_final":final_layout}));
        eprintln!("completed {} chunks", n);
    }
    println!("{}",serde_json::to_string_pretty(&json!({"kind":"fts_layout_probe","warmups":2,"samples":7,"variants":["legacy","narrow_materialized","rank_match"],"reports":reports})).unwrap());
}
