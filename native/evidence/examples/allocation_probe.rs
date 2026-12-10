//! Allocation-request diagnostic for one actual Rust operation per process.
//! This counts Rust System allocator requests, not SQLite C allocations,
//! allocator overhead, OS working set, or a production latency benchmark.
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
        }
        ptr
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let ptr = System.alloc_zeroed(l);
        if !ptr.is_null() {
            ALLOCS.fetch_add(1, Relaxed);
            REQUESTED.fetch_add(l.size(), Relaxed);
            add(l.size());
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
    Mark {
        live,
        allocs: ALLOCS.load(Relaxed),
        reallocs: REALLOCS.load(Relaxed),
        requested: REQUESTED.load(Relaxed),
    }
}
fn finish(m: Mark) -> serde_json::Value {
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
    let case = &args[0];
    let (result, memory) = if case == "parse" {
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
    println!(
        "{}",
        json!({"case":case,"result_sha256":sha(result.to_string().as_bytes()),"rust_allocator":memory})
    );
}
