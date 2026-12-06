//! Synthetic reproducibility fixture, never model evidence.
use crate::{
    common::*,
    paired::{self, ARMS, V2},
};
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
const CASES: [&str; 2] = ["alpha", "beta"];
fn file(root: &Path, name: &str, raw: &[u8]) -> Result<Value> {
    let path = root.join(name);
    io(fs::create_dir_all(path.parent().unwrap()))?;
    let mut f = io(OpenOptions::new().write(true).create_new(true).open(&path))?;
    io(f.write_all(raw))?;
    Ok(json!({"path":name,"sha256":sha(raw)}))
}
fn cases(root: &Path) -> Result<Value> {
    let mut cases = serde_json::Map::new();
    for c in CASES {
        let input = file(
            root,
            &format!("inputs/{c}.txt"),
            format!("SYNTHETIC_FIXTURE_ONLY:{c}").as_bytes(),
        )?;
        cases.insert(
            c.into(),
            json!({"input":input,"expected_tests":["ac-answer"]}),
        );
    }
    Ok(Value::Object(cases))
}
fn rubric(root: &Path) -> Result<Value> {
    let mut cases = serde_json::Map::new();
    for c in CASES {
        cases.insert(c.into(),json!([{"id":"ac-answer","path":"answer.txt","operator":"exact_text","expected":"MATCH"}]));
    }
    file(
        root,
        "rubric.json",
        json!({"version":"benchmark-declarative-qa.v1","cases":cases})
            .to_string()
            .as_bytes(),
    )
}
fn passed(case: &str, n: u64, arm: &str) -> bool {
    matches!(
        (case, n, arm),
        ("alpha", 1, _) | ("alpha", 2, "agent_flow") | ("beta", 1, "direct")
    )
}
fn trial(root: &Path, c: &str, n: u64, arm: &str) -> Result<Value> {
    let ok = passed(c, n, arm);
    let name = format!("{c}-{n}-{arm}");
    let workspace = format!("runs/{name}");
    let output = file(
        root,
        &format!("{workspace}/answer.txt"),
        if ok { b"MATCH" } else { b"MISS" },
    )?;
    let tail = if ok {
        ""
    } else {
        "<failure message=\"fixture mismatch\"/>"
    };
    let xml = format!(
        "<testsuite name=\"{name}\"><testcase name=\"ac-answer\">{tail}</testcase></testsuite>"
    );
    let mut report = file(root, &format!("reports/{name}.xml"), xml.as_bytes())?;
    report["format"] = json!("junit");
    Ok(
        json!({"case":c,"repeat":n,"arm":arm,"workspace":workspace,"output":{"path":"answer.txt","sha256":output["sha256"]},
        "report":report,"usage":{"source":"operator_report","duration_seconds":2.0*n as f64+if arm=="agent_flow"{1.0}else{0.0},
        "model_calls":0,"input_tokens":null,"output_tokens":null,"cost_usd":null}}),
    )
}
fn suite(root: &Path) -> Result<Value> {
    let environment = file(
        root,
        "environment.json",
        br#"{"runtime":"local-only","model":false}"#,
    )?;
    let rubric = rubric(root)?;
    let cases = cases(root)?;
    let mut trials = vec![];
    for c in CASES {
        for n in 1..=2 {
            for arm in ARMS {
                trials.push(trial(root, c, n, arm)?);
            }
        }
    }
    Ok(
        json!({"version":V2,"model_id":"synthetic-no-model","provenance":"synthetic_fixture","environment":environment,
        "rubric":rubric,"cases":cases,"repetitions":2,"trials":trials}),
    )
}
pub fn create(root: &Path) -> Result<PathBuf> {
    let parent = root
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    require(
        !root.exists() && !linked(root)? && parent.is_dir(),
        "paired_fixture_requires_new_directory",
    )?;
    require(!linked(parent)?, "paired_fixture_parent_link")?;
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        let mut builder = builder;
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
        builder
    };
    io(builder.create(root))?;
    let raw = suite(root)?.to_string();
    file(root, "suite.json", raw.as_bytes())?;
    Ok(root.join("suite.json"))
}
pub fn run(root: &Path) -> Result<Value> {
    let path = create(root)?;
    let pin = sha(&io(fs::read(&path))?);
    Ok(json!({"fixture":display(&path)?,"result":paired::compare(&path,&pin)?}))
}
