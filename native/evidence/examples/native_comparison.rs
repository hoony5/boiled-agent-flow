//! Compare two native evidence CLI executables using identical requests.
//! CLI latency includes process launch, JSON encoding and output transfer.
#[path = "support/aggregate.rs"]
mod aggregate;
use boiled_evidence_core::{common::sha, store};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::Instant,
};

fn graph(n: usize, shape: &str) -> Value {
    json!((0..n)
        .map(|i| {
            let mut deps = Vec::new();
            if shape == "diamond_tail" && i > 0 {
                match i {
                    1 | 2 => deps.push("t00000".into()),
                    3 => {
                        deps.push("t00001".into());
                        deps.push("t00002".into());
                    }
                    _ => deps.push(format!("t{:05}", i - 1)),
                }
            } else if shape == "diamond" && i > 0 {
                match i % 3 {
                    0 => {
                        deps.push(format!("t{:05}", i - 2));
                        deps.push(format!("t{:05}", i - 1));
                        deps.push(format!("t{:05}", i - 3));
                    }
                    1 => deps.push(format!("t{:05}", i - 1)),
                    _ => deps.push(format!("t{:05}", i - 2)),
                }
            } else if i > 0 {
                let p = if shape == "forest" {
                    (i - 1) / 2
                } else {
                    i - 1
                };
                deps.push(format!("t{p:05}"));
            }
            if shape == "joined" && i > 2 {
                deps.push(format!("t{:05}", i - 3));
            }
            (format!("t{i:05}"), json!({"depends_on":deps}))
        })
        .collect::<BTreeMap<_, _>>())
}
fn interleaved(n: usize, joined: bool) -> Value {
    let mut tasks = BTreeMap::new();
    for i in 0..n / 2 {
        let parents = if i == 0 {
            vec![]
        } else if i % 3 == 0 {
            vec![i - 1, i - 2, i - 3]
        } else if i % 3 == 1 {
            vec![i - 1]
        } else {
            vec![i - 2]
        };
        for lane in 0..2 {
            tasks.insert(
                format!("t{:05}", 2 * i + lane),
                json!({"depends_on":
                parents.iter().map(|p|format!("t{:05}",2*p+lane)).collect::<Vec<_>>() }),
            );
        }
    }
    if joined {
        tasks.insert(
            format!("t{n:05}"),
            json!({"depends_on":[format!("t{:05}",n-2),format!("t{:05}",n-1)]}),
        );
    }
    json!(tasks)
}
fn call(exe: &Path, raw: &[u8]) -> (Value, f64) {
    let began = Instant::now();
    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(raw).unwrap();
    let out = child.wait_with_output().unwrap();
    let elapsed = began.elapsed().as_secs_f64() * 1000.0;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["ok"], true);
    (value, elapsed)
}
fn stats(mut ms: Vec<f64>) -> Value {
    ms.sort_by(f64::total_cmp);
    json!({"p50_ms":ms[ms.len()/2],"p95_ms":ms[(ms.len()*95).div_ceil(100)-1],"samples_ms":ms})
}
fn compare(before: &Path, after: &Path, request: &Value, repeats: usize) -> Value {
    let raw = request.to_string();
    let expected = call(before, raw.as_bytes()).0;
    for exe in [after, before, after] {
        assert_eq!(call(exe, raw.as_bytes()).0, expected);
    }
    let mut times = [vec![], vec![]];
    for i in 0..repeats {
        for j in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
            let (actual, ms) = call([before, after][j], raw.as_bytes());
            assert_eq!(actual, expected);
            times[j].push(ms);
        }
    }
    let [a, b] = times.map(stats);
    let speedup = a["p50_ms"].as_f64().unwrap() / b["p50_ms"].as_f64().unwrap();
    json!({"before":a,"after":b,"speedup_p50":speedup,
        "result_sha256":sha(expected.to_string().as_bytes()),
        "binary_bytes":{"before":before.metadata().unwrap().len(),"after":after.metadata().unwrap().len()}})
}

fn followup(exes: &[&Path]) -> Value {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    std::fs::create_dir(&root).unwrap();
    let mut entries = Vec::new();
    for i in 0..160 {
        let file = root.join(format!("source-{i:04}.md"));
        let mut content = format!("# Source {i}\n");
        for j in 0..12 {
            content.push_str(&format!("## Procedure {j}\nAlways verify transaction rollback and check the snapshot before recovery.\nRun validation, review the result and preserve verification evidence.\n"));
        }
        std::fs::write(&file, content).unwrap();
        entries.push(json!({"name":format!("owner-{i:04}"),"path":file}));
    }
    let db = d.path().join("index.sqlite3");
    let request = json!({"op":"rag_build","db":db,"roots":[root],"entries":entries});
    let rag = compare(exes[0], exes[1], &request, 7);
    // Compare complete logical rows, not just rebuild counters. The database
    // is replaced by each run, so compare two read-only SQL snapshots.
    let snapshot = |exe: &Path| {
        call(exe, request.to_string().as_bytes());
        let conn = store::open(&db).unwrap();
        let mut tables = serde_json::Map::new();
        for table in [
            "source_documents",
            "source_chunks",
            "chunk_facets",
            "chunk_relations",
            "chunk_fts",
            "index_metadata",
        ] {
            let mut statement = conn.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = statement.column_count();
            let mut rows = statement
                .query_map([], |row| {
                    let mut values = Vec::new();
                    for i in 0..columns {
                        use rusqlite::types::ValueRef;
                        values.push(match row.get_ref(i)? {
                            ValueRef::Null => Value::Null,
                            ValueRef::Integer(n) => json!(n),
                            ValueRef::Real(n) => json!(n),
                            ValueRef::Text(s) => json!(std::str::from_utf8(s).unwrap()),
                            ValueRef::Blob(b) => json!(b),
                        });
                    }
                    Ok(serde_json::to_string(&values).unwrap())
                })
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            rows.sort_unstable();
            tables.insert(table.into(), json!(rows));
        }
        sha(serde_json::to_string(&tables).unwrap().as_bytes())
    };
    let logical_pin = snapshot(exes[0]);
    assert_eq!(logical_pin, snapshot(exes[1]));
    let tasks: BTreeMap<_, _> = (0..10_000)
        .map(|i| {
            (
                format!("t{i:05}"),
                json!({"duration":{"lower":1+i%17,"upper":25+i%31}}),
            )
        })
        .collect();
    let lanes = compare(
        exes[2],
        exes[3],
        &json!({"op":"schedule","max_workers":8000,"tasks":tasks}),
        7,
    );
    json!({"kind":"native_followup_comparison","warmups_per_arm":2,"samples_per_arm":7,
        "cases":{"lanes_10000_tasks_8000_workers":lanes,"rag_160_sources_12_sections":rag},
        "rag_logical_rows_sha256":logical_pin,"model_calls":0,"peak_memory_measured":false})
}
fn rag_guards(before: &Path, after: &Path) -> Value {
    let mut results = serde_json::Map::new();
    for guards in [0, 1, 2] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("corpus");
        std::fs::create_dir(&root).unwrap();
        let entries: Vec<_> = (0..80).map(|i| {
            let file = root.join(format!("source-{i:04}.md"));
            let mut text = format!("# Source {i}\n");
            if guards > 0 {
                text.push_str("## Preconditions\nRequired: verify transaction rollback snapshot and artifact evidence.\n");
            }
            for j in 0..8 {
                text.push_str(&format!("## Procedure {j}\nRun transaction rollback and verify the snapshot and artifact evidence.\n"));
            }
            if guards > 1 {
                text.push_str("## Constraints\nDo not perform transaction rollback without verified snapshot and artifact evidence.\n");
            }
            std::fs::write(&file,text).unwrap();
            json!({"name":format!("owner-{i:04}"),"path":file})
        }).collect();
        let db = d.path().join("index.sqlite3");
        call(
            before,
            json!({"op":"rag_build","db":db,"roots":[root],"entries":entries})
                .to_string()
                .as_bytes(),
        );
        for budget in [512, 16_000, 36_000] {
            let request = json!({"op":"rag_search","db":db,"roots":[root],
                "question":"Verify transaction rollback snapshot recovery artifact evidence",
                "aliases":["verify transaction"],"budget_bytes":budget});
            results.insert(
                format!("guards_{guards}_budget_{budget}"),
                compare(before, after, &request, 31),
            );
        }
    }
    // Each single-section source fits in one chunk. This covers the exact
    // full-source digest reuse path independently of the guard fixtures.
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    std::fs::create_dir(&root).unwrap();
    let entries: Vec<_> = (0..32)
        .map(|i| {
            let path = root.join(format!("whole-{i:04}.md"));
            std::fs::write(
                &path,
                "# Verify transaction rollback\nPreserve the snapshot and artifact evidence.\n",
            )
            .unwrap();
            json!({"name":format!("whole-{i:04}"),"path":path})
        })
        .collect();
    let db = d.path().join("index.sqlite3");
    call(
        before,
        json!({"op":"rag_build","db":db,"roots":[root],"entries":entries})
            .to_string()
            .as_bytes(),
    );
    let request = json!({"op":"rag_search","db":db,"roots":[root],"question":"Verify transaction rollback snapshot artifact evidence","budget_bytes":36000});
    results.insert(
        "whole_source_chunks".into(),
        compare(before, after, &request, 31),
    );
    json!({"kind":"native_rag_guard_comparison","warmups_per_arm":2,"samples_per_arm":31,
        "baseline_sha256":sha(&std::fs::read(before).unwrap()),
        "candidate_sha256":sha(&std::fs::read(after).unwrap()),
        "model_calls":0,"peak_memory_measured":false,"cases":results})
}

fn rag_scale(before: &Path, after: &Path) -> Value {
    let mut results = serde_json::Map::new();
    let mut indexes = Vec::new();
    for (sources, guards) in [(80, 0), (80, 1), (80, 3), (800, 3), (2400, 3)] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("corpus");
        std::fs::create_dir(&root).unwrap();
        let entries:Vec<_>=(0..sources).map(|i| {
            let path=root.join(format!("source-{i:04}.md"));
            let mut text=format!("# Source {i}\n");
            if guards>0 {
                text.push_str("## Preconditions\nRequired: verify transaction rollback snapshot and artifact evidence.\n");
            }
            for j in 0..8 {
                if guards>1 && j==4 {
                    text.push_str("## Constraints\nDo not perform transaction rollback without the snapshot and artifact evidence.\n");
                }
                text.push_str(&format!("## Procedure {j}\nRun transaction rollback and verify the snapshot and artifact evidence.\n"));
            }
            if guards>2 {
                text.push_str("## Safety constraint\nNever omit transaction rollback snapshot or artifact evidence.\n");
            }
            std::fs::write(&path,text).unwrap();
            json!({"name":format!("owner-{i:04}"),"path":path})
        }).collect();
        let db = d.path().join("index.sqlite3");
        let (build, build_ms) = call(
            before,
            json!({"op":"rag_build","db":db,"roots":[root],"entries":entries})
                .to_string()
                .as_bytes(),
        );
        indexes.push(json!({"sources":sources,"guard_sections_per_source":guards,
            "indexed_sources":build["result"]["sources"],"indexed_chunks":build["result"]["chunks"],
            "index_bytes":db.metadata().unwrap().len(),"baseline_index_build_ms":build_ms}));
        let mut queries = Vec::new();
        if sources == 80 {
            queries.push(("small_budget", 512, vec![]));
            queries.push(("broad", 16_000, vec![]));
        } else {
            queries.push(("broad", 16_000, vec![]));
            queries.push((
                "owner_filtered",
                16_000,
                (0..16)
                    .map(|i| format!("owner-{:04}", i * (sources / 16)))
                    .collect::<Vec<_>>(),
            ));
        }
        for (name, budget, owners) in queries {
            let request = json!({"op":"rag_search","db":db,"roots":[root],
                "question":"Verify transaction rollback snapshot recovery artifact evidence",
                "aliases":["verify transaction"],"budget_bytes":budget,"owners":owners});
            let response = call(before, request.to_string().as_bytes()).0;
            let mut measured = compare(before, after, &request, 21);
            measured["candidate_count"] = response["result"]["candidate_count"].clone();
            measured["selected_chunk_count"] = response["result"]["selected_chunk_count"].clone();
            results.insert(
                format!("sources_{sources}_guards_{guards}_{name}"),
                measured,
            );
        }
    }
    json!({"kind":"native_rag_scale_comparison","warmups_per_arm":2,"samples_per_arm":21,
        "baseline_sha256":sha(&std::fs::read(before).unwrap()),
        "candidate_sha256":sha(&std::fs::read(after).unwrap()),
        "model_calls":0,"peak_memory_measured":false,"indexes":indexes,"cases":results})
}

fn query_hotpaths(before: &Path, after: &Path) -> Value {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let tokens: Vec<_> = [
        "rust",
        "transaction",
        "rollback",
        "snapshot",
        "verify",
        "evidence",
        "recovery",
        "validation",
        "artifact",
        "integrity",
        "constraint",
        "precondition",
        "nonexistent",
        "verify transaction",
        "verify",
        "mutex",
        "thread",
        "memory",
        "allocation",
        "reference",
        "network",
        "state",
        "session",
        "atomic",
        "concurrency",
        "error",
        "result",
        "database",
        "query",
        "timeout",
        "guard",
        "worker",
        "agent",
    ]
    .into_iter()
    .collect();
    let mut results = serde_json::Map::new();
    for (name, n, token_count, text) in [
        (
            "short_3",
            512,
            3,
            "verify transaction rollback and preserve recovery evidence.".to_owned(),
        ),
        (
            "repetitive_15",
            512,
            15,
            "review the operational record and validate each artifact. ".repeat(32),
        ),
        (
            "sparse_33",
            256,
            33,
            ("the quick brown fox jumps over a lazy dog. ".repeat(256)) + " snapshot verify",
        ),
        ("dense_33", 256, 33, tokens.join(" ").repeat(8)),
    ] {
        let hits:Vec<_>=(0..n).map(|i|json!({
            "chunk_id":format!("chunk-{i:04}"),"skill_name":match i%4 {0=>"storage-rust",1=>"storage-Kotlin",2=>"other-UNITY",_=>"storage-검증"},
            "heading_path":["Recovery","Snapshot"],"description":"Rust transaction recovery","content":text,
            "facets":{"verification":true}
        })).collect();
        let request = json!({"op":"skill_rank","hits":hits,"tokens":tokens[..token_count],
            "owners":["storage-rust","storage-Kotlin"],"weak_terms":["verify"],"technologies":["rust","kotlin","unity"],
            "penalty_technologies":["rust","kotlin","unity"],"families":[["rust","kotlin"]],"dimensions":["verification"],
            "phase_dimension":"verification","cross_domain":true,"has_job":true});
        let mut v = compare(before, after, &request, 21);
        v["hits"] = json!(n);
        v["tokens"] = json!(token_count);
        v["content_bytes"] = json!(text.len());
        results.insert(format!("rank_{name}"), v);
    }
    for (name,fixture) in [
        ("integers",json!((0..100000u64).collect::<Vec<_>>())),
        ("objects",json!((0..20000u64).map(|i|json!({"id":i,"name":"검증","verified":true,"duration_ms":i*3,"metrics":{"count":i,"score":42}})).collect::<Vec<_>>())),
        ("mixed",json!((0..10000u64).map(|i|json!({"id":i,"value":i as f64/7.0,"negative":-(i as i64),"name":"café 😀"})).collect::<Vec<_>>())),
    ] {
        let raw=fixture.to_string();
        let request=json!({"op":"json_canonical","raw_base64":STANDARD.encode(raw.as_bytes())});
        let mut v=compare(before,after,&request,21);
        v["input_bytes"]=json!(raw.len());
        results.insert(format!("canonical_{name}"),v);
    }
    json!({"kind":"native_query_hotpaths_comparison","pairs":21,"warmups_per_arm":2,
        "baseline_sha256":sha(&std::fs::read(before).unwrap()),
        "candidate_sha256":sha(&std::fs::read(after).unwrap()),"cases":results})
}

fn journal_aggregate(before: &Path, after: &Path) -> Value {
    let d = tempfile::tempdir().unwrap();
    let mut cases = serde_json::Map::new();
    for n in [2000, 12000] {
        let raw = aggregate::journal_fixture(n);
        let file = d.path().join(format!("journal-{n}.jsonl"));
        std::fs::write(&file, &raw).unwrap();
        for observe in [false, true] {
            let request = json!({"op":"journal_fold_segment","path":file,"seq":0,"previous":"0".repeat(64),"has_state":false,"observe":observe});
            let mut result = compare(before, after, &request, 15);
            result["input_bytes"] = json!(raw.len());
            result["tasks"] = json!(n);
            cases.insert(format!("journal_{n}_{observe}"), result);
        }
    }
    let raw = aggregate::journal_balanced_fixture(128, 128);
    let file = d.path().join("journal-balanced.jsonl");
    std::fs::write(&file, &raw).unwrap();
    let request = json!({"op":"journal_fold_segment","path":file,"seq":0,"previous":"0".repeat(64),"has_state":false,"observe":false});
    let mut value = compare(before, after, &request, 15);
    value["input_bytes"] = json!(raw.len());
    cases.insert("journal_balanced_128x128".into(), value);
    for n in [2000, 20000] {
        let rows = aggregate::provider_rows(n);
        let request = json!({"op":"provider_round_summary","rows":rows,"tariff":["1","0.1","1.25","2.5","5"],"ttl":"30m","elapsed_ms":10});
        let mut result = compare(before, after, &request, 15);
        result["rows"] = json!(n);
        cases.insert(format!("provider_{n}"), result);
    }
    json!({"kind":"journal_provider_aggregate_cli","pairs":15,"baseline_sha256":sha(&std::fs::read(before).unwrap()),
        "candidate_sha256":sha(&std::fs::read(after).unwrap()),"cases":cases})
}

fn projection_comparison(before: &Path, after: &Path) -> Value {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut cases = serde_json::Map::new();
    for (n, sparse, ignored) in [
        (2000, false, false),
        (20000, false, false),
        (20000, true, false),
        (20000, false, true),
    ] {
        let mut raw = String::new();
        for i in 0..n {
            let seq = if i > 0 && i % 17 == 0 { i - 1 } else { i };
            let seq = if sparse {
                seq as u64 * 1048576
            } else {
                seq as u64
            };
            if ignored {
                raw.push_str(&format!("data: {{\"type\":\"response.output_text.delta\",\"sequence_number\":{seq},\"delta\":\"x\",\"ignored\":{{\"id\":\"ignored\",\"nested\":[{{\"a\":1,\"b\":true}},null]}}}}\n\n"));
            } else {
                raw.push_str(&format!("data: {{\"type\":\"response.output_text.delta\",\"sequence_number\":{seq},\"delta\":\"x\"}}\n\n"));
            }
        }
        raw.push_str("data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"output\":[{\"id\":\"complete\"}]}}\n\ndata: [DONE]\n\n");
        let request = json!({"op":"sse_summarize","raw_base64":STANDARD.encode(raw.as_bytes()),"elapsed_seconds":vec![0.0;n+2]});
        let mut result = compare(before, after, &request, 15);
        result["events"] = json!(n);
        result["frame_bytes"] = json!(raw.len());
        cases.insert(format!("sse_{n}_sparse_{sparse}_ignored_{ignored}"), result);
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.md");
    let text = (0..1000)
        .map(|i| format!("## Procedure {i}\nVerify transaction rollback. 검증 결과.\n"))
        .collect::<String>();
    std::fs::write(&path, text).unwrap();
    let req = json!({"op":"parse_markdown","path":path,"roots":[dir.path()]});
    let mut result = compare(before, after, &req, 15);
    result["sections"] = json!(1000);
    cases.insert("markdown_1000".into(), result);
    json!({"kind":"native_fixed_projection_cli","pairs":15,"baseline_sha256":sha(&std::fs::read(before).unwrap()),
        "candidate_sha256":sha(&std::fs::read(after).unwrap()),"cases":cases})
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 3 && args[0] == "--journal-aggregate" {
        println!(
            "{}",
            serde_json::to_string_pretty(&journal_aggregate(
                Path::new(&args[1]),
                Path::new(&args[2])
            ))
            .unwrap()
        );
        return;
    }
    if args.len() == 3 && args[0] == "--projection" {
        println!(
            "{}",
            serde_json::to_string_pretty(&projection_comparison(
                Path::new(&args[1]),
                Path::new(&args[2])
            ))
            .unwrap()
        );
        return;
    }
    if args.len() == 3 && args[0] == "--query-hotpaths" {
        println!(
            "{}",
            serde_json::to_string_pretty(&query_hotpaths(Path::new(&args[1]), Path::new(&args[2])))
                .unwrap()
        );
        return;
    }
    if args.len() == 3 && args[0] == "--rag-scale" {
        println!(
            "{}",
            serde_json::to_string_pretty(&rag_scale(Path::new(&args[1]), Path::new(&args[2])))
                .unwrap()
        );
        return;
    }
    if args.len() == 3 && args[0] == "--rag-guards" {
        println!(
            "{}",
            serde_json::to_string_pretty(&rag_guards(Path::new(&args[1]), Path::new(&args[2])))
                .unwrap()
        );
        return;
    }
    if args.len() == 3 && args[0] == "--hotpaths" {
        let before = Path::new(&args[1]);
        let after = Path::new(&args[2]);
        let mut results = serde_json::Map::new();
        for (name, tasks) in [
            ("dense_diamonds_3000", graph(3000, "diamond")),
            ("connected_diamonds_18001", interleaved(18000, true)),
            ("disconnected_diamonds_18000", interleaved(18000, false)),
            ("repeated_diamonds_18000", graph(18000, "diamond")),
            ("chain_12000", graph(12000, "chain")),
        ] {
            results.insert(
                name.into(),
                compare(
                    before,
                    after,
                    &json!({"op":"dispatch_priority","tasks":tasks}),
                    31,
                ),
            );
        }
        let hits: Vec<_> = (0..512).map(|i| json!({
            "chunk_id":format!("chunk-{i:04}"),"skill_name":"storage-rust",
            "heading_path":["Recovery","Snapshot"],"description":"Rust transaction recovery",
            "content":if i % 4 == 0 {
                "Verify transaction rollback and preserve recovery evidence. ".repeat(32)
            } else {
                "Review the operational record and validate each artifact. ".repeat(32)
            },
            "facets":{"verification":true}
        })).collect();
        let request = json!({"op":"skill_rank","hits":hits,
            "tokens":["rust","transaction","rollback","snapshot","verify","evidence","recovery",
            "validation","artifact","integrity","constraint","precondition","nonexistent","verify transaction","verify"],
            "owners":["storage-rust"],"weak_terms":["verify"],"technologies":["rust"],
            "penalty_technologies":["rust"],"families":[],"dimensions":["verification"],
            "phase_dimension":"verification","cross_domain":true,"has_job":true});
        results.insert(
            "skill_rank_512_hits".into(),
            compare(before, after, &request, 31),
        );
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("corpus");
        std::fs::create_dir(&root).unwrap();
        let entries: Vec<_> = (0..80).map(|i| {
            let file = root.join(format!("source-{i:04}.md"));
            let mut text = format!("# Source {i}\n");
            for j in 0..8 {
                text.push_str(&format!("## Procedure {j}\nVerify transaction rollback before recovery. Preserve the snapshot and artifact evidence.\n"));
            }
            std::fs::write(&file,text).unwrap();
            json!({"name":format!("owner-{i:04}"),"path":file})
        }).collect();
        let db = d.path().join("index.sqlite3");
        call(
            before,
            json!({"op":"rag_build","db":db,"roots":[root],"entries":entries})
                .to_string()
                .as_bytes(),
        );
        let request = json!({"op":"rag_search","db":db,"roots":[root],
            "question":"Verify transaction rollback snapshot recovery artifact evidence",
            "aliases":["verify transaction"],"budget_bytes":16000});
        results.insert(
            "rag_search_80_sources_640_sections".into(),
            compare(before, after, &request, 31),
        );
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
            "kind":"native_hotpath_comparison","warmups_per_arm":2,"samples_per_arm":31,
            "baseline_sha256":sha(&std::fs::read(before).unwrap()),
            "candidate_sha256":sha(&std::fs::read(after).unwrap()),
            "model_calls":0,"peak_memory_measured":false,"cases":results}))
            .unwrap()
        );
        return;
    }

    if args.len() == 3 && args[0] == "--blocked" {
        let before = Path::new(&args[1]);
        let after = Path::new(&args[2]);
        let mut results = serde_json::Map::new();
        for (name, tasks) in [
            ("disconnected_diamonds_18000", interleaved(18000, false)),
            ("connected_diamonds_18001", interleaved(18000, true)),
            ("repeated_diamonds_18000", graph(18000, "diamond")),
            ("dense_diamonds_3000", graph(3000, "diamond")),
            ("chain_12000", graph(12000, "chain")),
        ] {
            results.insert(
                name.into(),
                compare(
                    before,
                    after,
                    &json!({"op":"dispatch_priority","tasks":tasks}),
                    7,
                ),
            );
        }
        println!(
            "{}",
            serde_json::to_string_pretty(
                &json!({"kind":"component_blocked_cli_comparison","cases":results,
            "warmups_per_arm":2,"samples_per_arm":7,"model_calls":0})
            )
            .unwrap()
        );
        return;
    }
    if args.len() == 3 && args[0] == "--poteto" {
        let before = Path::new(&args[1]);
        let after = Path::new(&args[2]);
        let mut results = serde_json::Map::new();
        for (name, n, shape) in [
            ("sparse_diamond_tail_18000", 18000, "diamond_tail"),
            ("sparse_diamonds_18000", 18000, "diamond"),
            ("dense_diamond_3000", 3000, "diamond"),
            ("chain_12000", 12000, "chain"),
        ] {
            results.insert(
                name.into(),
                compare(
                    before,
                    after,
                    &json!({"op":"dispatch_priority","tasks":graph(n,shape)}),
                    7,
                ),
            );
        }
        println!(
            "{}",
            serde_json::to_string_pretty(
                &json!({"kind":"poteto_sparse_cli_comparison","cases":results,
            "warmups_per_arm":2,"samples_per_arm":7,"model_calls":0,"peak_memory_measured":false})
            )
            .unwrap()
        );
        return;
    }
    if args.len() == 3 && args[0] == "--dispatch" {
        let before = Path::new(&args[1]);
        let after = Path::new(&args[2]);
        let mut results = serde_json::Map::new();
        for (name, n, shape) in [
            ("joined_1500", 1500, "joined"),
            ("joined_12000", 12000, "joined"),
            ("diamond_3000", 3000, "diamond"),
            ("forest_12000", 12000, "forest"),
        ] {
            results.insert(
                name.into(),
                compare(
                    before,
                    after,
                    &json!({"op":"dispatch_priority","tasks":graph(n,shape)}),
                    15,
                ),
            );
        }
        println!("{}", serde_json::to_string_pretty(&json!({"kind":"native_dispatch_comparison","cases":results,"warmups_per_arm":2,"samples_per_arm":15,"model_calls":0})).unwrap());
        return;
    }
    if args.len() == 5 && args[0] == "--followup" {
        let exes: Vec<_> = args[1..].iter().map(Path::new).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&followup(&exes)).unwrap()
        );
        return;
    }
    assert_eq!(
        args.len(),
        2,
        "usage: native_comparison BEFORE_EVIDENCE_EXE AFTER_EVIDENCE_EXE"
    );
    let before = Path::new(&args[0]);
    let after = Path::new(&args[1]);
    let d = tempfile::tempdir().unwrap();
    let run = d.path().join("run");
    let artifacts = run.join("artifacts");
    std::fs::create_dir_all(&artifacts).unwrap();
    std::fs::write(
        artifacts.join("payload.bin"),
        (0..8_000_000).map(|i| i as u8).collect::<Vec<_>>(),
    )
    .unwrap();
    let cases = [
        (
            "chain",
            json!({"op":"dispatch_priority","tasks":graph(12000,"chain")}),
        ),
        (
            "forest",
            json!({"op":"dispatch_priority","tasks":graph(12000,"forest")}),
        ),
        (
            "joined",
            json!({"op":"dispatch_priority","tasks":graph(1500,"joined")}),
        ),
        (
            "artifact",
            json!({"op":"artifact_read","run":run,"relative":"payload.bin"}),
        ),
    ];
    let mut rows = serde_json::Map::new();
    for (name, request) in cases {
        let raw = request.to_string();
        let a = call(before, raw.as_bytes()).0;
        let b = call(after, raw.as_bytes()).0;
        assert_eq!(a, b);
        let pin = sha(a.to_string().as_bytes());
        let mut times = [vec![], vec![]];
        for i in 0..15 {
            for j in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                let (actual, ms) = call([before, after][j], raw.as_bytes());
                assert_eq!(actual, a);
                times[j].push(ms);
            }
        }
        let [a, b] = times.map(stats);
        let speedup = a["p50_ms"].as_f64().unwrap() / b["p50_ms"].as_f64().unwrap();
        rows.insert(
            name.into(),
            json!({"before":a,"after":b,"speedup_p50":speedup,"result_sha256":pin}),
        );
    }
    println!("{}",serde_json::to_string_pretty(&json!({"kind":"native_cli_comparison","cases":rows,
        "binary_bytes":{"before":before.metadata().unwrap().len(),"after":after.metadata().unwrap().len()},
        "model_calls":0,"peak_memory_measured":false})).unwrap());
}
