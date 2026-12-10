//! Human-facing CLI for the same native operations as the JSON interface.
use crate::{
    artifact, common::*, owned_io, paired, paired_fixture, qa, reports, retrieval, store,
    strict_json,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

const HELP: &str = "boiled-evidence [JSON stdin]\n\
    boiled-evidence rag build --db FILE --source FILE... [--root DIR...]\n\
    boiled-evidence rag build-v2 --db FILE --source FILE... [--root DIR...]\n\
    boiled-evidence rag search --db FILE --query TEXT [--root DIR...] [--owner NAME...] [--dimension NAME...] [--alias TERM...] [--ignore-term TERM...] [--budget-bytes N] [--full-content]\n\
    boiled-evidence rag verify --db FILE [--root DIR...]\n\
    boiled-evidence rag info --db FILE\n\
    boiled-evidence qa counts --report FILE --format junit|trx\n\
    boiled-evidence qa report --report FILE --sha256 HEX --format junit|trx --case ID --required ID...\n\
    boiled-evidence qa declarative --workspace DIR --rubric FILE --sha256 HEX --case ID --required ID...\n\
    boiled-evidence artifact --run DIR --relative PATH [--sha256 HEX] [--out NEW_FILE]\n\
    boiled-evidence json validate --file FILE [--sha256 HEX]\n\
    boiled-evidence json canonical --file FILE [--sha256 HEX] [--out NEW_FILE]\n\
    boiled-evidence compare --suite FILE --suite-sha256 HEX [--out FILE]\n\
    boiled-evidence fixture --out NEW_DIRECTORY";

pub fn help() -> &'static str {
    HELP
}

#[derive(Default)]
struct Options {
    values: BTreeMap<String, Vec<String>>,
    full_content: bool,
}
impl Options {
    fn parse(args: &[String], allowed: &[&str], repeated: &[&str], full: bool) -> Result<Self> {
        let mut out = Self::default();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            if full && arg == "--full-content" && !out.full_content {
                out.full_content = true;
                continue;
            }
            require(allowed.contains(&arg.as_str()), "invalid_cli_option")?;
            let value = it.next().ok_or("missing_cli_option_value")?;
            require(!value.starts_with("--"), "missing_cli_option_value")?;
            let row = out.values.entry(arg.clone()).or_default();
            require(
                row.is_empty() || repeated.contains(&arg.as_str()),
                "duplicate_cli_option",
            )?;
            row.push(value.clone());
        }
        Ok(out)
    }
    fn optional(&self, key: &str) -> Option<&str> {
        self.values
            .get(key)
            .and_then(|v| v.first())
            .map(String::as_str)
    }
    fn required(&self, key: &str) -> Result<&str> {
        self.optional(key)
            .ok_or_else(|| format!("required_cli_option:{key}"))
    }
    fn many(&self, key: &str) -> Vec<String> {
        self.values.get(key).cloned().unwrap_or_default()
    }
    fn paths(&self, key: &str) -> Vec<PathBuf> {
        self.many(key).into_iter().map(PathBuf::from).collect()
    }
}

fn entry(path: PathBuf) -> Result<store::Entry> {
    let name = path
        .parent()
        .and_then(Path::file_name)
        .or_else(|| path.file_stem())
        .and_then(|n| n.to_str())
        .ok_or("evidence_rag_owner_required")?
        .to_owned();
    Ok(store::Entry {
        name,
        path,
        // The native store reads, verifies its allowed root, hashes and
        // parses one snapshot. There is no externally supplied pin here.
        sha256: None,
        references: vec![],
        skipped_references: 0,
    })
}
fn brief(hit: &Value) -> Result<Value> {
    let mut out = serde_json::Map::new();
    for key in [
        "chunk_id",
        "skill_name",
        "source_path",
        "start_line",
        "end_line",
        "source_sha256",
        "content_sha256",
        "retrieval_score",
    ] {
        out.insert(
            key.into(),
            hit.get(key).ok_or("invalid_search_hit")?.clone(),
        );
    }
    if let Some(terms) = hit.get("matched_terms") {
        out.insert("matched_terms".into(), terms.clone());
    } else if hit["selection_reason"] == "same_source_guard" {
        // Guards are chosen for source constraints, not lexical matches.
        out.insert("matched_terms".into(), json!([]));
        out.insert("selection_reason".into(), json!("same_source_guard"));
    } else {
        return Err("invalid_search_hit".into());
    }
    let preview: String = fields(hit, "content")?.chars().take(180).collect();
    out.insert("preview".into(), json!(preview));
    Ok(Value::Object(out))
}
fn rag(args: &[String]) -> Result<Value> {
    let (action, args) = args.split_first().ok_or("missing_rag_action")?;
    let (allowed, repeats, full): (&[&str], &[&str], bool) = match action.as_str() {
        "build" | "build-v2" => (
            &["--db", "--source", "--root"],
            &["--source", "--root"],
            false,
        ),
        "search" => (
            &[
                "--db",
                "--query",
                "--root",
                "--owner",
                "--dimension",
                "--alias",
                "--ignore-term",
                "--budget-bytes",
            ],
            &[
                "--root",
                "--owner",
                "--dimension",
                "--alias",
                "--ignore-term",
            ],
            true,
        ),
        "verify" => (&["--db", "--root"], &["--root"], false),
        "info" => (&["--db"], &[], false),
        _ => return Err("invalid_rag_action".into()),
    };
    let o = Options::parse(args, allowed, repeats, full)?;
    let db = PathBuf::from(o.required("--db")?);
    let roots = o.paths("--root");
    match action.as_str() {
        "build" | "build-v2" => {
            let paths = o.paths("--source");
            require(
                !paths.is_empty() && paths.len() <= 50_000,
                "evidence_rag_sources_required_or_limit",
            )?;
            let entries = paths.into_iter().map(entry).collect::<Result<_>>()?;
            if action == "build-v2" {
                store::rebuild_v2(&db, entries, &roots)
            } else {
                store::rebuild(&db, entries, &roots)
            }
        }
        "search" => {
            let budget = o
                .optional("--budget-bytes")
                .unwrap_or("16000")
                .parse()
                .map_err(|_| "skill_rag_context_budget_invalid")?;
            require(
                (1..=36_000).contains(&budget),
                "skill_rag_context_budget_invalid",
            )?;
            let mut result = retrieval::search(retrieval::Search {
                db,
                question: o.required("--query")?.into(),
                roots,
                owners: o.many("--owner"),
                dimensions: o.many("--dimension"),
                budget_bytes: budget,
                ignored_terms: o.many("--ignore-term"),
                aliases: o.many("--alias"),
            })?;
            if !o.full_content {
                result["hits"] = json!(arr(&result, "hits")?
                    .iter()
                    .map(brief)
                    .collect::<Result<Vec<_>>>()?);
            }
            Ok(result)
        }
        "verify" => store::verify(&db, &roots),
        "info" => store::info(&db),
        _ => unreachable!(),
    }
}

fn local_qa(args: &[String]) -> Result<Value> {
    let (action, args) = args.split_first().ok_or("missing_qa_action")?;
    match action.as_str() {
        "counts" => {
            let o = Options::parse(args, &["--report", "--format"], &[], false)?;
            let format = o.required("--format")?;
            let raw = qa::file(Path::new(o.required("--report")?), 2_000_000)?;
            reports::report_counts(&raw, format)
        }
        "report" => {
            let o = Options::parse(
                args,
                &["--report", "--sha256", "--format", "--case", "--required"],
                &["--required"],
                false,
            )?;
            reports::evaluate(reports::Report {
                report_file: o.required("--report")?.into(),
                report_sha: o.required("--sha256")?.into(),
                case_id: o.required("--case")?.into(),
                required: o.many("--required"),
                fmt: o.required("--format")?.into(),
            })
        }
        "declarative" => {
            let o = Options::parse(
                args,
                &[
                    "--workspace",
                    "--rubric",
                    "--sha256",
                    "--case",
                    "--required",
                ],
                &["--required"],
                false,
            )?;
            qa::declarative(qa::Declarative {
                workspace: o.required("--workspace")?.into(),
                rubric_file: o.required("--rubric")?.into(),
                rubric_sha: o.required("--sha256")?.into(),
                case_id: o.required("--case")?.into(),
                required: o.many("--required"),
            })
        }
        _ => Err("invalid_qa_action".into()),
    }
}

fn artifact_command(args: &[String]) -> Result<Value> {
    let o = Options::parse(
        args,
        &["--run", "--relative", "--sha256", "--out"],
        &[],
        false,
    )?;
    let run = Path::new(o.required("--run")?);
    let relative = o.required("--relative")?;
    let pin = o.optional("--sha256");
    require(pin.is_none_or(digest_ok), "invalid_artifact_sha256")?;
    let snapshot = artifact::read_owned(run, relative, None, false)?;
    let (digest, raw) = snapshot.split_at(64);
    let digest = std::str::from_utf8(digest).map_err(|_| "invalid_artifact_digest")?;
    require(pin.is_none_or(|p| p == digest), "artifact_receipt_drift")?;
    if let Some(out) = o.optional("--out") {
        owned_io::create(Path::new(out), raw)?;
    }
    Ok(json!({"path":relative,"size":raw.len(),"sha256":digest}))
}

fn json_command(args: &[String]) -> Result<Value> {
    let (action, args) = args.split_first().ok_or("missing_json_action")?;
    let canonical = match action.as_str() {
        "validate" => false,
        "canonical" => true,
        _ => return Err("invalid_json_action".into()),
    };
    let allowed: &[&str] = if canonical {
        &["--file", "--sha256", "--out"]
    } else {
        &["--file", "--sha256"]
    };
    let o = Options::parse(args, allowed, &[], false)?;
    let pin = o.optional("--sha256");
    require(pin.is_none_or(digest_ok), "invalid_json_sha256")?;
    let raw = owned_io::read(Path::new(o.required("--file")?), owned_io::MAX_BYTES)?;
    let digest = sha(&raw);
    require(
        pin.is_none_or(|p| p == digest),
        "json_input_sha256_mismatch",
    )?;
    if !canonical {
        strict_json::object(&raw)?;
        return Ok(json!({"valid_object":true,"size":raw.len(),"sha256":digest}));
    }
    let bytes = strict_json::canonical_bytes(&raw)?;
    if let Some(out) = o.optional("--out") {
        owned_io::create(Path::new(out), &bytes)?;
    }
    Ok(json!({"source_sha256":digest,"size":bytes.len(),"sha256":sha(&bytes)}))
}

/// Named commands retain the old result shapes. JSON stdin keeps its envelope.
pub fn run(args: &[String]) -> Result<Value> {
    let (action, args) = args.split_first().ok_or("missing_cli_action")?;
    match action.as_str() {
        "rag" => rag(args),
        "qa" => local_qa(args),
        "artifact" => artifact_command(args),
        "json" => json_command(args),
        "compare" => {
            let o = Options::parse(args, &["--suite", "--suite-sha256", "--out"], &[], false)?;
            let value = paired::compare(
                Path::new(o.required("--suite")?),
                o.required("--suite-sha256")?,
            )?;
            if let Some(path) = o.optional("--out") {
                let mut file = io(OpenOptions::new().write(true).create_new(true).open(path))?;
                io(writeln!(
                    file,
                    "{}",
                    serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?
                ))?;
            }
            Ok(value)
        }
        "fixture" => {
            let o = Options::parse(args, &["--out"], &[], false)?;
            paired_fixture::run(Path::new(o.required("--out")?))
        }
        _ => Err("invalid_cli_action".into()),
    }
}
