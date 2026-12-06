//! Frozen paired evaluation over actual pinned local evidence; no model execution.
use crate::{common::*, qa, reports};
use serde::{
    de::{MapAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Path, PathBuf},
};
pub const V1: &str = "agent-flow-local-paired-scorecard.v1";
pub const V2: &str = "agent-flow-local-paired-scorecard.v2";
pub const ARMS: [&str; 2] = ["direct", "agent_flow"];
const METRICS: [(&str, &str); 5] = [
    ("duration_seconds", "duration"),
    ("cost_usd", "reported_cost_usd"),
    ("model_calls", "reported_model_calls"),
    ("input_tokens", "reported_input_tokens"),
    ("output_tokens", "reported_output_tokens"),
];

#[derive(Deserialize)]
struct CaseOrder {
    #[serde(deserialize_with = "ordered_keys")]
    cases: Vec<String>,
}
fn ordered_keys<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Vec<String>, D::Error> {
    struct Keys;
    impl<'de> Visitor<'de> for Keys {
        type Value = Vec<String>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("case map")
        }
        fn visit_map<A: MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            let mut seen = BTreeSet::new();
            while let Some((k, _)) = map.next_entry::<String, serde::de::IgnoredAny>()? {
                if seen.insert(k.clone()) {
                    out.push(k);
                }
            }
            Ok(out)
        }
    }
    d.deserialize_map(Keys)
}
fn exact(v: &Value, keys: &[&str], error: &str) -> Result<()> {
    require(
        v.as_object()
            .is_some_and(|m| m.len() == keys.len() && keys.iter().all(|k| m.contains_key(*k))),
        error,
    )
}
#[derive(Clone)]
struct Pin {
    path: String,
    digest: String,
}
fn pin(v: &Value) -> Result<Pin> {
    exact(v, &["path", "sha256"], "paired_frozen_evidence_invalid")?;
    let digest = fields(v, "sha256")?;
    require(digest_ok(digest), "paired_frozen_sha256_required")?;
    Ok(Pin {
        path: fields(v, "path")?.into(),
        digest: digest.into(),
    })
}
fn safe(root: &Path, name: &str, dir: bool) -> Result<PathBuf> {
    require(!linked(root)?, "paired_evidence_link_forbidden")?;
    let relative = safe_relative(name, true)?;
    let base = absolute(root)?;
    let mut path = base.clone();
    for part in relative.components() {
        path.push(part);
        require(!linked(&path)?, "paired_evidence_link_forbidden")?;
    }
    let real = absolute(&path)?;
    require(
        real.starts_with(&base),
        "paired_evidence_outside_suite_root",
    )?;
    if dir {
        require(real.is_dir(), "paired_frozen_workspace_unsafe")?;
    }
    Ok(real)
}
fn evidence(root: &Path, p: &Pin, limit: u64) -> Result<String> {
    let bytes = qa::file(&safe(root, &p.path, false)?, limit)?;
    require(sha(&bytes) == p.digest, "paired_frozen_evidence_sha_drift")?;
    Ok(p.digest.clone())
}
struct Case {
    tests: Vec<String>,
    input: Option<String>,
}
struct Suite {
    order: Vec<String>,
    cases: BTreeMap<String, Case>,
    repeats: u64,
    provenance: Option<Frozen>,
}
struct Frozen {
    model: String,
    provenance: String,
    rubric: Pin,
    environment: String,
}
fn dimensions(data: &Value) -> Result<u64> {
    require(
        data["cases"]
            .as_object()
            .is_some_and(|m| (1..=40).contains(&m.len())),
        "paired_cases_invalid",
    )?;
    let repeats = data["repetitions"]
        .as_u64()
        .filter(|n| (1..=10).contains(n))
        .ok_or("paired_repeat_invalid")?;
    require(
        data["trials"].as_array().is_some_and(|a| a.len() <= 800),
        "paired_trial_count_invalid",
    )?;
    Ok(repeats)
}
fn case_map(root: &Path, data: &Value, frozen: bool) -> Result<BTreeMap<String, Case>> {
    let mut out = BTreeMap::new();
    for (id, record) in data["cases"].as_object().unwrap() {
        require(
            (1..=100).contains(&id.chars().count()),
            "paired_case_id_invalid",
        )?;
        let (tests, input) = if frozen {
            exact(
                record,
                &["input", "expected_tests"],
                "paired_frozen_case_invalid",
            )?;
            (&record["expected_tests"], Some(pin(&record["input"])?))
        } else {
            (record, None)
        };
        let tests: Vec<String> = decode(tests.clone())?;
        qa::ids(&tests)?;
        let input = input.map(|p| evidence(root, &p, 2_000_000)).transpose()?;
        out.insert(id.clone(), Case { tests, input });
    }
    Ok(out)
}
fn frozen(root: &Path, data: &Value) -> Result<Frozen> {
    let model = fields(data, "model_id")?;
    require(
        (1..=120).contains(&model.chars().count()),
        "paired_frozen_model_id_invalid",
    )?;
    let provenance = fields(data, "provenance")?;
    require(
        matches!(provenance, "operator_supplied" | "synthetic_fixture"),
        "paired_frozen_provenance_invalid",
    )?;
    let rubric = pin(&data["rubric"])?;
    evidence(root, &rubric, 2_000_000)?;
    let environment = evidence(root, &pin(&data["environment"])?, 2_000_000)?;
    Ok(Frozen {
        model: model.into(),
        provenance: provenance.into(),
        rubric,
        environment,
    })
}
fn suite(root: &Path, data: &Value, order: Vec<String>) -> Result<Suite> {
    let v2 = data["version"] == V2;
    if v2 {
        exact(
            data,
            &[
                "version",
                "model_id",
                "provenance",
                "environment",
                "rubric",
                "cases",
                "repetitions",
                "trials",
            ],
            "paired_frozen_fields_invalid",
        )?;
    } else {
        exact(
            data,
            &["version", "cases", "repetitions", "trials"],
            "paired_suite_fields_invalid",
        )?;
        require(data["version"] == V1, "paired_suite_version_invalid")?;
    }
    let repeats = dimensions(data)?;
    let cases = case_map(root, data, v2)?;
    let provenance = if v2 { Some(frozen(root, data)?) } else { None };
    require(
        order.len() == cases.len() && order.iter().all(|id| cases.contains_key(id)),
        "paired_cases_invalid",
    )?;
    Ok(Suite {
        order,
        cases,
        repeats,
        provenance,
    })
}
type Key = (String, u64, String);
struct Trial {
    passed: bool,
    qa_sha: String,
    usage: Value,
    frozen: Option<FrozenTrial>,
}
struct FrozenTrial {
    input: String,
    output: String,
    rubric: String,
    reported: bool,
    local: bool,
}
type Trials = BTreeMap<Key, Trial>;
fn key(row: &Value, s: &Suite) -> Result<Key> {
    let case = fields(row, "case")?;
    let arm = fields(row, "arm")?;
    let error = if s.provenance.is_some() {
        "paired_frozen_trial_identity_invalid"
    } else {
        "paired_unknown_trial_identity"
    };
    require(s.cases.contains_key(case) && ARMS.contains(&arm), error)?;
    let repeat = row["repeat"]
        .as_u64()
        .filter(|n| (1..=s.repeats).contains(n))
        .ok_or("paired_trial_repeat_invalid")?;
    Ok((case.into(), repeat, arm.into()))
}
fn usage(v: &Value) -> Result<Value> {
    if v.is_null() {
        return Ok(Value::Null);
    }
    exact(
        v,
        &[
            "duration_seconds",
            "model_calls",
            "input_tokens",
            "output_tokens",
            "cost_usd",
            "source",
        ],
        "paired_usage_fields_invalid",
    )?;
    require(
        v["source"]
            .as_str()
            .is_some_and(|s| matches!(s, "operator_report" | "provider_cli_report")),
        "paired_usage_source_invalid",
    )?;
    for (k, _) in METRICS {
        let n = &v[k];
        if n.is_null() {
            continue;
        }
        let valid = n
            .as_f64()
            .is_some_and(|x| x.is_finite() && (0.0..=1e15).contains(&x));
        let integer = matches!(k, "model_calls" | "input_tokens" | "output_tokens");
        require(
            valid && (!integer || n.as_u64().is_some()),
            &format!("paired_usage_number_invalid:{k}"),
        )?;
    }
    Ok(v.clone())
}
struct ReportPin {
    path: PathBuf,
    sha: String,
    fmt: String,
}
fn report_pin(root: &Path, v: &Value, is_frozen: bool) -> Result<ReportPin> {
    exact(
        v,
        &["path", "sha256", "format"],
        if is_frozen {
            "paired_frozen_report_invalid"
        } else {
            "paired_report_fields_invalid"
        },
    )?;
    Ok(ReportPin {
        path: safe(root, fields(v, "path")?, false)?,
        sha: fields(v, "sha256")?.into(),
        fmt: fields(v, "format")?.into(),
    })
}
fn report(p: &ReportPin, case: &str, tests: &[String]) -> Result<bool> {
    let r = reports::evaluate(reports::Report {
        report_file: p.path.clone(),
        report_sha: p.sha.clone(),
        case_id: case.into(),
        required: tests.to_vec(),
        fmt: p.fmt.clone(),
    })?;
    Ok(r["failed"] == 0)
}
fn v2_trial(
    root: &Path,
    row: &Value,
    id: &Key,
    s: &Suite,
    p: &ReportPin,
    workspace: &Path,
) -> Result<Trial> {
    let f = s.provenance.as_ref().unwrap();
    let case = &s.cases[&id.0];
    let output = evidence(workspace, &pin(&row["output"])?, 1_000_000)?;
    let reported = report(p, &id.0, &case.tests)?;
    let local = qa::declarative(qa::Declarative {
        workspace: workspace.into(),
        rubric_file: safe(root, &f.rubric.path, false)?,
        rubric_sha: f.rubric.digest.clone(),
        case_id: id.0.clone(),
        required: case.tests.clone(),
    })?;
    let local_pass = local["failed"] == 0;
    Ok(Trial {
        passed: reported && local_pass,
        qa_sha: p.sha.clone(),
        usage: usage(&row["usage"])?,
        frozen: Some(FrozenTrial {
            input: case.input.clone().unwrap(),
            output,
            rubric: f.rubric.digest.clone(),
            reported,
            local: local_pass,
        }),
    })
}
fn trials(root: &Path, data: &Value, s: &Suite) -> Result<Trials> {
    let mut out = Trials::new();
    let mut workspaces = BTreeSet::new();
    let mut reports = BTreeSet::new();
    let v2 = s.provenance.is_some();
    for row in data["trials"].as_array().unwrap() {
        if v2 {
            exact(
                row,
                &[
                    "case",
                    "repeat",
                    "arm",
                    "workspace",
                    "output",
                    "report",
                    "usage",
                ],
                "paired_frozen_trial_fields_invalid",
            )?;
        } else {
            exact(
                row,
                &["case", "repeat", "arm", "report", "usage"],
                "paired_trial_fields_invalid",
            )?;
        }
        let id = key(row, s)?;
        if !v2 {
            require(!out.contains_key(&id), "paired_duplicate_trial")?;
        }
        let p = report_pin(root, &row["report"], v2)?;
        let value = if v2 {
            let workspace = safe(root, fields(row, "workspace")?, true)?;
            require(
                !out.contains_key(&id)
                    && workspaces.insert(workspace.clone())
                    && reports.insert(p.path.clone()),
                "paired_frozen_duplicate_trial_or_evidence",
            )?;
            v2_trial(root, row, &id, s, &p, &workspace)?
        } else {
            let passed = report(&p, &id.0, &s.cases[&id.0].tests)?;
            Trial {
                passed,
                qa_sha: p.sha,
                usage: usage(&row["usage"])?,
                frozen: None,
            }
        };
        out.insert(id, value);
    }
    Ok(out)
}
pub fn compare(file: &Path, pinned: &str) -> Result<Value> {
    let raw = qa::file(file, 2_000_000)?;
    require(sha(&raw) == pinned, "paired_suite_sha_changed")?;
    let data: Value = serde_json::from_slice(&raw).map_err(|_| "paired_suite_json_invalid")?;
    let order: CaseOrder = serde_json::from_slice(&raw).map_err(|_| "paired_cases_invalid")?;
    let root = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let spec = suite(root, &data, order.cases)?;
    let rows = trials(root, &data, &spec)?;
    summary::summarize(&spec, &rows, pinned)
}
mod summary {
    use super::*;
    type Pair<'a> = [&'a Trial; 2];
    struct Pairs<'a> {
        complete: Vec<Pair<'a>>,
        missing: Vec<Value>,
        cases: Vec<Value>,
    }
    fn pairs<'a>(s: &Suite, rows: &'a Trials) -> Pairs<'a> {
        let mut result = Pairs {
            complete: vec![],
            missing: vec![],
            cases: vec![],
        };
        for case in &s.order {
            for repeat in 1..=s.repeats {
                let d = rows.get(&(case.clone(), repeat, ARMS[0].into()));
                let f = rows.get(&(case.clone(), repeat, ARMS[1].into()));
                match (d, f) {
                    (Some(d), Some(f)) => {
                        result.complete.push([d, f]);
                        result.cases.push(json!({"case":case,"repeat":repeat,"direct_passed":d.passed,
                            "agent_flow_passed":f.passed,"direct_qa_sha256":d.qa_sha,"agent_flow_qa_sha256":f.qa_sha}));
                    }
                    _ => {
                        let mut missing = vec![];
                        if d.is_none() {
                            missing.push(ARMS[0]);
                        }
                        if f.is_none() {
                            missing.push(ARMS[1]);
                        }
                        result
                            .missing
                            .push(json!({"case":case,"repeat":repeat,"missing":missing}));
                    }
                }
            }
        }
        result
    }
    fn rounded(n: f64, places: usize) -> Value {
        // Format from the binary float (ties-to-even), matching Python's decimal rounding.
        json!(format!("{n:.places$}")
            .parse::<f64>()
            .expect("finite rounded number"))
    }
    fn sum_f64(values: &[&Value]) -> f64 {
        let (mut total, mut correction) = (0.0f64, 0.0f64);
        for value in values {
            let n = value.as_f64().unwrap();
            let t = total + n;
            correction += if total.abs() >= n.abs() {
                (total - t) + n
            } else {
                (n - t) + total
            };
            total = t;
        }
        total + correction
    }
    fn total(values: &[&Value], n: usize) -> Value {
        if n == 0 || n != values.len() {
            return Value::Null;
        }
        if values.iter().all(|v| v.as_u64().is_some()) {
            json!(values.iter().map(|v| v.as_u64().unwrap()).sum::<u64>())
        } else {
            rounded(sum_f64(values), 6)
        }
    }
    fn distribution(pairs: &[Pair], arm: usize, key: &str) -> Value {
        let mut vals: Vec<_> = pairs
            .iter()
            .filter_map(|p| {
                let a = &p[arm].usage[key];
                let b = &p[1 - arm].usage[key];
                (!a.is_null() && !b.is_null()).then_some(a)
            })
            .collect();
        vals.sort_by(|a, b| a.as_f64().unwrap().total_cmp(&b.as_f64().unwrap()));
        let n = vals.len();
        let (p50, p95) = if n == 0 {
            (Value::Null, Value::Null)
        } else {
            let median = if n % 2 == 1 {
                vals[n / 2].as_f64().unwrap()
            } else {
                (vals[n / 2 - 1].as_f64().unwrap() + vals[n / 2].as_f64().unwrap()) / 2.0
            };
            let p95 = vals[(n * 95).div_ceil(100) - 1].as_f64().unwrap();
            (rounded(median, 3), rounded(p95, 3))
        };
        json!({"samples":n,"p50":p50,"p95":p95,"total":total(&vals,pairs.len())})
    }
    fn arm(pairs: &[Pair], index: usize) -> Value {
        let count = pairs.iter().filter(|p| p[index].passed).count();
        let rate = if pairs.is_empty() {
            Value::Null
        } else {
            rounded(100.0 * count as f64 / pairs.len() as f64, 2)
        };
        let mut result =
            json!({"evaluated":pairs.len(),"passed_reported_tests":count,"pass_rate_percent":rate});
        for (key, field) in METRICS {
            result[field] = distribution(pairs, index, key);
        }
        result
    }
    fn outcomes(pairs: &[Pair]) -> Value {
        let mut counts = [0usize; 4];
        for p in pairs {
            counts[(p[0].passed as usize) * 2 + (p[1].passed as usize)] += 1;
        }
        json!({"both":counts[3],"agent_flow_only":counts[1],"direct_only":counts[2],"neither":counts[0]})
    }
    fn receipt(id: &Key, r: &Trial) -> Value {
        let mut v = json!({"case":id.0,"repeat":id.1,"arm":id.2,"qa_sha256":r.qa_sha,"passed":r.passed,
            "source":r.usage["source"].as_str().unwrap_or("unreported")});
        if let Some(f) = &r.frozen {
            v["input_sha256"] = json!(f.input);
            v["output_sha256"] = json!(f.output);
            v["rubric_sha256"] = json!(f.rubric);
            v["reported_passed"] = json!(f.reported);
            v["declarative_passed"] = json!(f.local);
        }
        v
    }
    fn provenance(s: &Suite, rows: &Trials, result: &mut Value) {
        if let Some(f) = &s.provenance {
            let mismatch: Vec<_> = rows
                .iter()
                .filter_map(|(id, r)| {
                    let a = r.frozen.as_ref()?;
                    (a.reported != a.local).then(|| json!({"case":id.0,"repeat":id.1,"arm":id.2}))
                })
                .collect();
            result["suite_version"] = json!(V2);
            result["model_id"] = json!(f.model);
            result["provenance"] = json!(f.provenance);
            result["rubric_sha256"] = json!(f.rubric.digest);
            result["environment_sha256"] = json!(f.environment);
            result["case_input_sha256"] = json!(s
                .cases
                .iter()
                .map(|(id, c)| (id, &c.input))
                .collect::<BTreeMap<_, _>>());
            result["model_and_env_equal_operator_asserted"] = json!(true);
            result["local_qa_concordant"] = json!(mismatch.is_empty());
            result["local_qa_disagreements"] = json!(mismatch);
        }
    }
    pub(super) fn summarize(s: &Suite, rows: &Trials, pinned: &str) -> Result<Value> {
        let pairs = pairs(s, rows);
        let direct = arm(&pairs.complete, 0);
        let flow = arm(&pairs.complete, 1);
        let delta = match (
            direct["pass_rate_percent"].as_f64(),
            flow["pass_rate_percent"].as_f64(),
        ) {
            (Some(a), Some(b)) => rounded(b - a, 2),
            _ => Value::Null,
        };
        let receipts: Vec<_> = rows.iter().map(|(id, r)| receipt(id, r)).collect();
        let mut result = json!({"status":if pairs.missing.is_empty(){"complete_pairs"}else{"incomplete_pair_coverage"},
            "suite_sha256":pinned,"expected_pairs":s.cases.len() as u64*s.repeats,
            "comparable_pairs":pairs.complete.len(),"incomplete_pairs":pairs.missing,
            "independent_product_qa":false,"usage_independently_authenticated":false,"model_calls_by_comparator":0,
            "trial_receipts":receipts,"direct":direct,"agent_flow":flow,"outcomes":outcomes(&pairs.complete),
            "paired_cases":pairs.cases,"pass_rate_delta_percentage_points":delta});
        provenance(s, rows, &mut result);
        Ok(result)
    }
}
