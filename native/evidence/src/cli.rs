//! Human-facing CLI for the same native operations as the JSON interface.
use crate::{common::*, paired, paired_fixture, retrieval, store};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

const HELP: &str = "boiled-evidence [JSON stdin]\n\
    boiled-evidence rag build --db FILE --source FILE... [--root DIR...]\n\
    boiled-evidence rag search --db FILE --query TEXT [--root DIR...] [--owner NAME...] [--dimension NAME...] [--budget-bytes N] [--full-content]\n\
    boiled-evidence rag verify --db FILE [--root DIR...]\n\
    boiled-evidence rag info --db FILE\n\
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

fn entry(path: PathBuf, roots: &[PathBuf]) -> Result<store::Entry> {
    let name = path
        .parent()
        .and_then(Path::file_name)
        .or_else(|| path.file_stem())
        .and_then(|n| n.to_str())
        .ok_or("evidence_rag_owner_required")?
        .to_owned();
    let (path, bytes) = source(
        &path,
        None,
        roots,
        "skill_rag_source_sha_drift_reindex_required",
    )?;
    Ok(store::Entry {
        name,
        path,
        sha256: Some(sha(&bytes)),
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
        "matched_terms",
    ] {
        out.insert(
            key.into(),
            hit.get(key).ok_or("invalid_search_hit")?.clone(),
        );
    }
    let preview: String = fields(hit, "content")?.chars().take(180).collect();
    out.insert("preview".into(), json!(preview));
    Ok(Value::Object(out))
}
fn rag(args: &[String]) -> Result<Value> {
    let (action, args) = args.split_first().ok_or("missing_rag_action")?;
    let (allowed, repeats, full): (&[&str], &[&str], bool) = match action.as_str() {
        "build" => (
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
                "--budget-bytes",
            ],
            &["--root", "--owner", "--dimension"],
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
        "build" => {
            let paths = o.paths("--source");
            require(
                !paths.is_empty() && paths.len() <= 50_000,
                "evidence_rag_sources_required_or_limit",
            )?;
            let entries = paths
                .into_iter()
                .map(|p| entry(p, &roots))
                .collect::<Result<_>>()?;
            store::rebuild(&db, entries, &roots)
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
                ignored_terms: vec![],
                aliases: vec![],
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

/// Named commands retain the old result shapes. JSON stdin keeps its envelope.
pub fn run(args: &[String]) -> Result<Value> {
    let (action, args) = args.split_first().ok_or("missing_cli_action")?;
    match action.as_str() {
        "rag" => rag(args),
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
