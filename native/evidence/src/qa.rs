use crate::common::*;
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::LazyLock,
};
pub const VERSION: &str = "benchmark-declarative-qa.v1";
static ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[a-z][a-z0-9_-]{0,63}|[a-z][a-z0-9]{1,2}-[A-Z][A-Z0-9]{1,3}-(?:00[1-9]|0[1-9][0-9]|[1-9][0-9]{2,}))$").unwrap()
});
fn valid_id(s: &str) -> bool {
    (1..=120).contains(&s.chars().count())
}
pub fn ids(xs: &[String]) -> Result<()> {
    require(
        (1..=128).contains(&xs.len()),
        "qa_expected_test_ids_required",
    )?;
    require(
        xs.iter().all(|s| valid_id(s)),
        "qa_expected_test_id_invalid",
    )?;
    require(
        xs.iter().collect::<BTreeSet<_>>().len() == xs.len(),
        "qa_duplicate_expected_test_id",
    )
}
pub fn file(path: &Path, max: u64) -> Result<Vec<u8>> {
    bounded(
        path,
        max,
        1,
        Some("qa_local_file_size_or_hardlink"),
        "qa_unsafe_local_file",
        "qa_local_file_size_or_hardlink",
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declarative {
    pub workspace: PathBuf,
    pub rubric_file: PathBuf,
    pub rubric_sha: String,
    pub case_id: String,
    pub required: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    id: String,
    path: String,
    operator: String,
    expected: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rubric {
    version: String,
    cases: serde_json::Map<String, Value>,
}
fn rules(args: &Declarative, root: &Path) -> Result<Vec<Rule>> {
    require(
        args.case_id.len() <= 64 && ID.is_match(&args.case_id),
        "invalid_identifier:qa_case",
    )?;
    ids(&args.required)?;
    require(digest_ok(&args.rubric_sha), "qa_rubric_sha256_required")?;
    require(
        !absolute(&args.rubric_file)?.starts_with(root),
        "qa_hidden_rubric_inside_worker_workspace",
    )?;
    let raw = file(&args.rubric_file, 2_000_000)?;
    require(sha(&raw) == args.rubric_sha, "qa_rubric_source_hash_drift")?;
    let data: Rubric = crate::strict_json::parse_preserving(&raw, 2_000_000)
        .and_then(decode)
        .map_err(|_| "qa_rubric_contract_invalid")?;
    require(data.version == VERSION, "qa_rubric_version_invalid")?;
    let rs = data
        .cases
        .get(&args.case_id)
        .and_then(Value::as_array)
        .ok_or("qa_rule_count_mismatch")?;
    require(rs.len() == args.required.len(), "qa_rule_count_mismatch")?;
    let parsed: Vec<Rule> = rs
        .iter()
        .map(|v| serde_json::from_value(v.clone()).map_err(|_| "qa_rule_fields_invalid".to_owned()))
        .collect::<Result<_>>()?;
    for rule in &parsed {
        validate_rule(rule)?;
    }
    let names: BTreeSet<_> = parsed.iter().map(|r| &r.id).collect();
    require(names.len() == parsed.len(), "qa_duplicate_rule_id")?;
    require(
        names == args.required.iter().collect(),
        "qa_expected_test_identity_mismatch",
    )?;
    Ok(parsed)
}
fn validate_rule(r: &Rule) -> Result<()> {
    safe_relative(&r.path, true)?;
    require(
        matches!(r.operator.as_str(), "exists" | "contains" | "exact_text"),
        "qa_operator_not_allowed",
    )?;
    require(
        r.expected.chars().count() <= 4000,
        "qa_expected_text_invalid",
    )?;
    require(
        r.operator != "contains" || !r.expected.is_empty(),
        "qa_empty_contains_not_allowed",
    )
}
fn output(root: &Path, relative: &str) -> Result<Option<Vec<u8>>> {
    let rel = safe_relative(relative, true)?;
    let mut target = root.to_owned();
    for part in rel.components() {
        target.push(part);
        require(!linked(&target)?, "qa_linked_workspace_file_forbidden")?;
    }
    if !target.exists() {
        return Ok(None);
    }
    require(absolute(&target)?.starts_with(root), "qa_outside_workspace")?;
    file(&target, 1_000_000).map(Some)
}
fn one(root: &Path, r: &Rule) -> Result<Value> {
    let raw = output(root, &r.path)?;
    let pass = match &raw {
        None => false,
        Some(_) if r.operator == "exists" => true,
        Some(bytes) => {
            let text = std::str::from_utf8(bytes).map_err(|_| "qa_expected_utf8_text")?;
            if r.operator == "contains" {
                text.contains(&r.expected)
            } else {
                text == r.expected
            }
        }
    };
    Ok(
        json!({"id":r.id,"passed":pass,"actual_sha256":raw.as_ref().map(|b|sha(b)),"source_path":r.path,"operator":r.operator}),
    )
}
pub fn declarative(args: Declarative) -> Result<Value> {
    require(
        !linked(&args.workspace)? && args.workspace.is_dir(),
        "qa_workspace_invalid",
    )?;
    let root = absolute(&args.workspace)?;
    let rules = rules(&args, &root)?;
    let checks = rules
        .iter()
        .map(|r| one(&root, r))
        .collect::<Result<Vec<_>>>()?;
    result(
        checks,
        &args.rubric_sha,
        &args.case_id,
        "local_declarative_qa",
    )
}
fn attribute(s: &str) -> Result<String> {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#09;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c if (c as u32) >= 0x20 && c != '\u{fffe}' && c != '\u{ffff}' => out.push(c),
            _ => return Err("invalid_xml_attribute".into()),
        }
    }
    Ok(out)
}
fn xml(case: &str, checks: &[Value]) -> Result<String> {
    let mut text=format!("<?xml version='1.0' encoding='utf-8'?>\n<testsuite name=\"local-declarative-qa\" case=\"{}\" tests=\"{}\">",attribute(case)?,checks.len());
    for c in checks {
        text += &format!("<testcase name=\"{}\"", attribute(fields(c, "id")?)?);
        if c["passed"] == true {
            text += " />";
        } else {
            text += "><failure message=\"declared_assertion_not_met\" /></testcase>";
        }
    }
    text += "</testsuite>";
    Ok(text)
}
pub fn result(checks: Vec<Value>, pin: &str, case: &str, source: &str) -> Result<Value> {
    let pass = checks.iter().filter(|c| c["passed"] == true).count();
    Ok(
        json!({"case_id":case,"rubric_sha256":pin,"checks":checks,"passed":pass,"failed":checks.len()-pass,
        "xml":xml(case,&checks)?,"independent_product_qa":false,"source":source}),
    )
}
