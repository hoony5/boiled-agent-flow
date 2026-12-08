//! Compare two native evidence CLI executables using identical requests.
//! CLI latency includes process launch, JSON encoding and output transfer.
use boiled_evidence_core::common::sha;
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
            if i > 0 {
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
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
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
