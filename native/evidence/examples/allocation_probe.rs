//! Allocation-request diagnostic for one actual Rust operation per process.
//! This counts Rust System allocator requests, not SQLite C allocations,
//! allocator overhead, OS working set, or a production latency benchmark.
#[path = "support/aggregate.rs"]
mod aggregate;
#[path = "support/callsites.rs"]
mod callsites;
use boiled_evidence_core::{common::sha, markdown, sse};
use serde_json::json;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    path::Path,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
struct Counted;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static REALLOCS: AtomicUsize = AtomicUsize::new(0);
static REQUESTED: AtomicUsize = AtomicUsize::new(0);
fn add(n: usize) {
    let live = LIVE.fetch_add(n, Relaxed) + n;
    PEAK.fetch_max(live, Relaxed);
}
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let ptr = System.alloc(l);
        if !ptr.is_null() {
            ALLOCS.fetch_add(1, Relaxed);
            REQUESTED.fetch_add(l.size(), Relaxed);
            add(l.size());
            callsites::record(l.size(), false);
        }
        ptr
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let ptr = System.alloc_zeroed(l);
        if !ptr.is_null() {
            ALLOCS.fetch_add(1, Relaxed);
            REQUESTED.fetch_add(l.size(), Relaxed);
            add(l.size());
            callsites::record(l.size(), false);
        }
        ptr
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l);
        LIVE.fetch_sub(l.size(), Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let ptr = System.realloc(p, l, n);
        if !ptr.is_null() {
            REALLOCS.fetch_add(1, Relaxed);
            REQUESTED.fetch_add(n, Relaxed);
            callsites::record(n, true);
            if n >= l.size() {
                add(n - l.size());
            } else {
                LIVE.fetch_sub(l.size() - n, Relaxed);
            }
        }
        ptr
    }
}
#[global_allocator]
static ALLOCATOR: Counted = Counted;

struct Mark {
    live: usize,
    allocs: usize,
    reallocs: usize,
    requested: usize,
}
fn begin() -> Mark {
    let live = LIVE.load(Relaxed);
    PEAK.store(live, Relaxed);
    callsites::begin();
    Mark {
        live,
        allocs: ALLOCS.load(Relaxed),
        reallocs: REALLOCS.load(Relaxed),
        requested: REQUESTED.load(Relaxed),
    }
}
fn finish(m: Mark) -> serde_json::Value {
    callsites::end();
    let peak = PEAK.load(Relaxed);
    let live = LIVE.load(Relaxed);
    let allocations = ALLOCS.load(Relaxed) - m.allocs;
    let reallocations = REALLOCS.load(Relaxed) - m.reallocs;
    let requested = REQUESTED.load(Relaxed) - m.requested;
    json!({"allocation_calls":allocations,"reallocation_calls":reallocations,"requested_bytes":requested,
        "peak_requested_live_delta":peak.saturating_sub(m.live),"retained_requested_live_delta":live as i128-m.live as i128})
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    callsites::configure(args.iter().any(|s| s == "--callsites"));
    let case = &args[0];
    let (result, memory) = if case == "journal-file" {
        let n: usize = args[1].parse().unwrap();
        let raw = aggregate::journal_balanced_fixture(n, 128);
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("segment.jsonl");
        std::fs::write(&path, &raw).unwrap();
        drop(raw);
        let zero = "0".repeat(64);
        let run =
            || boiled_evidence_core::journal::fold_segment(&path, 0, &zero, false, false).unwrap();
        drop(run());
        let m = begin();
        let result = run();
        let memory = finish(m);
        (result, memory)
    } else if matches!(case.as_str(), "rag-search" | "rag-rebuild") {
        use boiled_evidence_core::{retrieval, store};
        let n: usize = args[1].parse().unwrap();
        assert!((1..=500).contains(&n));
        let d = tempfile::tempdir().unwrap();
        let root = args
            .iter()
            .find_map(|s| s.strip_prefix("--fixture-dir="))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| d.path().join("corpus"));
        std::fs::create_dir_all(&root).unwrap();
        let db = d.path().join("index.db");
        let entries: Vec<_> = (0..n)
            .map(|i| {
                let path = root.join(format!("source-{i:04}.md"));
                let mut text =
                    format!("---\nname: owner-{i:04}\ndescription: transaction recovery\n---\n");
                for j in 0..12 {
                    let body = if j % 4 == 0 {
                        "Do not omit constraints. 검증."
                    } else {
                        "Run transaction rollback and preserve recovery evidence."
                    };
                    text.push_str(&format!("## Procedure {j}\n{body}\n"));
                }
                std::fs::write(&path, &text).unwrap();
                json!({"name":format!("owner-{i:04}"),"path":path,"sha256":sha(text.as_bytes())})
            })
            .collect();
        let manifest = || serde_json::from_value::<Vec<store::Entry>>(json!(entries)).unwrap();
        store::rebuild_v2(&db, manifest(), std::slice::from_ref(&root)).unwrap();
        if case == "rag-search" {
            let request = json!({"db":db,"roots":[root],"question":"verify transaction rollback recovery evidence","budget_bytes":16000});
            let args = || serde_json::from_value::<retrieval::Search>(request.clone()).unwrap();
            drop(retrieval::search(args()).unwrap());
            let args = args();
            let m = begin();
            let result = retrieval::search(args).unwrap();
            let memory = finish(m);
            (result, memory)
        } else {
            let entries = manifest();
            let m = begin();
            let result = store::rebuild_v2(&db, entries, &[root]).unwrap();
            let memory = finish(m);
            (result, memory)
        }
    } else if matches!(case.as_str(), "journal-quiet" | "journal-observe") {
        let n: usize = args[1].parse().unwrap();
        let raw = aggregate::journal_fixture(n);
        let zero = "0".repeat(64);
        let run = || {
            boiled_evidence_core::journal::fold_segment_bytes(
                &raw,
                0,
                &zero,
                false,
                case == "journal-observe",
            )
            .unwrap()
        };
        drop(run());
        let m = begin();
        let result = run();
        let memory = finish(m);
        (result, memory)
    } else if case == "provider-aggregate" {
        let n: usize = args[1].parse().unwrap();
        let rows = aggregate::provider_rows(n);
        let tariff = json!(["1", "0.1", "1.25", "2.5", "5"]);
        let elapsed = json!(10);
        let run = || {
            boiled_evidence_core::provider_rounds::summarize(&rows, &tariff, "30m", &elapsed)
                .unwrap()
        };
        drop(run());
        let m = begin();
        let result = run();
        let memory = finish(m);
        (result, memory)
    } else if case == "hash-buffered" || case == "hash-streaming" {
        let n: usize = args[1].parse().unwrap();
        assert!((1..=50000).contains(&n));
        let input=json!((0..n as u64).map(|i|json!({"id":i,"name":"검증","verified":true,"duration_ms":i*3,"metrics":{"count":i,"score":42}})).collect::<Vec<_>>());
        let hash = || {
            if case == "hash-streaming" {
                boiled_evidence_core::strict_json::canonical_sha256(&input).unwrap()
            } else {
                sha(&boiled_evidence_core::strict_json::canonical(&input).unwrap())
            }
        };
        drop(hash());
        let m = begin();
        let digest = hash();
        let memory = finish(m);
        (json!({"canonical_sha256":digest}), memory)
    } else if case == "rank" {
        use boiled_evidence_core::skill_rank::{rank, Ranking};
        let n: usize = args[1].parse().unwrap();
        assert!((1..=512).contains(&n));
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
        let hits:Vec<_>=(0..n).map(|i|json!({"chunk_id":format!("chunk-{i:04}"),
            "skill_name":if i%2==0{"storage-rust"}else{"storage-Kotlin"},"heading_path":["Recovery","Snapshot"],
            "description":"Rust transaction recovery","content":"review the operational record and validate each artifact. ".repeat(32),
            "facets":{"verification":true}})).collect();
        let raw = json!({"hits":hits,"tokens":tokens,"owners":["storage-rust"],"weak_terms":["verify"],
            "technologies":["rust","kotlin"],"penalty_technologies":["rust","kotlin"],"families":[["rust","kotlin"]],
            "dimensions":["verification"],"phase_dimension":"verification","cross_domain":true,"has_job":true});
        let make = || serde_json::from_value::<Ranking>(raw.clone()).unwrap();
        drop(rank(make()).unwrap());
        let input = make();
        let m = begin();
        let result = rank(input).unwrap();
        let memory = finish(m);
        (result, memory)
    } else if case == "canonical" {
        let n: usize = args[1].parse().unwrap();
        assert!((1..=50000).contains(&n));
        let input=json!((0..n as u64).map(|i|json!({"id":i,"name":"검증","verified":true,"duration_ms":i*3,"metrics":{"count":i,"score":42}})).collect::<Vec<_>>());
        drop(boiled_evidence_core::strict_json::canonical(&input).unwrap());
        let m = begin();
        let bytes = boiled_evidence_core::strict_json::canonical(&input).unwrap();
        let memory = finish(m);
        (json!({"canonical_sha256":sha(&bytes)}), memory)
    } else if case == "parse" {
        let path = Path::new(&args[1]);
        // Warm regexes on exactly the same file and then drop the result.
        let warm = markdown::parse(path, None, &[]).unwrap();
        drop(warm);
        let m = begin();
        let result = markdown::parse(path, None, &[]).unwrap();
        let memory = finish(m);
        (result, memory)
    } else {
        let events: usize = args[1].parse().unwrap();
        assert!(events <= 1_000_000);
        let mut input = String::new();
        for i in 0..events {
            let index = if i > 0 && i % 17 == 0 { i - 1 } else { i };
            let sequence = match case.as_str() {
                "dense" => index as i128,
                "sparse" => index as i128 * 1048576,
                "negative" => -(index as i128),
                _ => panic!("unknown case"),
            };
            input.push_str(&format!("data: {{\"type\":\"response.output_text.delta\",\"sequence_number\":{sequence},\"delta\":\"x\"}}\n\n"));
        }
        input.push_str("data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\ndata: [DONE]\n\n");
        drop(sse::consume(&mut sse::Lines::new(b"data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n"),||Ok(0.0)).unwrap());
        let m = begin();
        let result = sse::consume(&mut sse::Lines::new(input.as_bytes()), || Ok(0.0)).unwrap();
        let memory = finish(m);
        (result, memory)
    };
    let mut receipt = json!({"case":case,"result_sha256":sha(result.to_string().as_bytes()),"rust_allocator":memory});
    let profile = callsites::report();
    if !profile.is_null() {
        receipt["callsites"] = profile;
    }
    println!("{receipt}");
}
