//! Numeric objective and completion projections from host-verified observations.
use crate::common::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn integer(v: &Value) -> Result<u64> {
    v.as_u64()
        .ok_or_else(|| "invalid_projection_integer".into())
}
fn number(v: &Value) -> Result<f64> {
    v.as_f64()
        .filter(|n| n.is_finite() && *n >= 0.0)
        .ok_or_else(|| "invalid_projection_number".into())
}
fn total(rows: &[Value], key: &str) -> Result<u64> {
    rows.iter().try_fold(0u64, |acc, r| {
        acc.checked_add(integer(&r[key])?)
            .ok_or_else(|| "projection_overflow".into())
    })
}
fn rounded(value: f64, digits: usize) -> Result<f64> {
    require(value.is_finite(), "invalid_projection_number")?;
    format!("{value:.digits$}")
        .parse::<f64>()
        .map_err(|_| "invalid_projection_number".into())
}
fn observed(kind: &str, rows: &[Value]) -> Result<(Value, u64)> {
    if rows.is_empty() {
        return Ok((Value::Null, 0));
    }
    match kind {
        "counter" => Ok((json!(total(rows, "delta")?), rows.len() as u64)),
        "gauge" => {
            let last = &rows[rows.len() - 1];
            number(&last["value"])?;
            Ok((last["value"].clone(), integer(&last["sample_count"])?))
        }
        "ratio" => {
            for row in rows {
                require(
                    integer(&row["numerator"])? <= integer(&row["denominator"])?,
                    "invalid_ratio_counts",
                )?;
            }
            let n = total(rows, "numerator")?;
            let d = total(rows, "denominator")?;
            require(n <= d, "invalid_ratio_counts")?;
            Ok((
                if d == 0 {
                    Value::Null
                } else {
                    json!(100.0 * n as f64 / d as f64)
                },
                d,
            ))
        }
        _ => Err("invalid_metric_kind".into()),
    }
}
pub fn metric(metric: &Value, rows: &[Value]) -> Result<Value> {
    require(rows.len() <= 100, "metric_observation_limit")?;
    let kind = fields(metric, "kind")?;
    require(
        matches!(kind, "counter" | "gauge" | "ratio"),
        "invalid_metric_kind",
    )?;
    let operator = fields(metric, "operator")?;
    require(matches!(operator, ">=" | "<="), "invalid_metric_operator")?;
    let target = number(&metric["target"])?;
    let minimum = integer(&metric["minimum_samples"])?;
    require(kind != "counter" || target > 0.0, "invalid_counter_target")?;
    let (current, samples) = observed(kind, rows)?;
    let value = current.as_f64();
    let passed = !rows.is_empty()
        && samples >= minimum
        && value.is_some_and(|v| {
            if operator == ">=" {
                v >= target
            } else {
                v <= target
            }
        });
    let progress = if samples < minimum || value.is_none() {
        0.0
    } else if matches!(kind, "counter" | "ratio") && operator == ">=" && target > 0.0 {
        (100.0 * value.unwrap_or(0.0) / target).min(100.0)
    } else if passed {
        100.0
    } else {
        0.0
    };
    let mut out = json!({});
    for key in [
        "id",
        "name",
        "unit",
        "label",
        "kind",
        "operator",
        "target",
        "minimum_samples",
        "evidence_kind",
    ] {
        if let Some(field) = metric.get(key) {
            require(
                field.is_string() || field.is_number(),
                "invalid_metric_metadata",
            )?;
            out[key] = field.clone();
        }
    }
    out["evidence_kind"] = metric
        .get("evidence_kind")
        .cloned()
        .unwrap_or(json!("manual_review"));
    out["current"] = if current.is_u64() {
        current
    } else if let Some(v) = value {
        json!(rounded(v, 6)?)
    } else {
        Value::Null
    };
    out["samples"] = json!(samples);
    out["observation_count"] = json!(rows.len());
    out["passed"] = json!(passed);
    out["progress_percent"] = json!(if passed {
        100.0
    } else {
        rounded(progress, 2)?.min(99.99)
    });
    out["verification_level"] = json!("supplied_observations");
    Ok(out)
}
pub fn metrics(values: &[Value], observations: &Value) -> Result<Value> {
    require(
        values.len() <= 24 && observations.is_object(),
        "invalid_metric_projection",
    )?;
    let mut rows = Vec::with_capacity(values.len());
    let mut ids = BTreeSet::new();
    for m in values {
        let id = fields(m, "id")?;
        require(
            !id.trim().is_empty() && ids.insert(id),
            "invalid_or_duplicate_metric_id",
        )?;
        let obs = match observations.get(id) {
            None => &[][..],
            Some(v) => v
                .as_array()
                .ok_or("invalid_metric_observations")?
                .as_slice(),
        };
        rows.push(metric(m, obs)?);
    }
    Ok(json!(rows))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskProgress {
    stage: String,
    acceptance: Vec<String>,
    passed_ac: BTreeSet<String>,
    verified: bool,
}
pub fn mission(tasks: Vec<TaskProgress>) -> Result<Value> {
    let mut stages = BTreeMap::<String, (usize, usize)>::new();
    let (mut done, mut total, mut accepted) = (0usize, 0usize, 0usize);
    let count = tasks.len();
    for t in tasks {
        let mut ids = BTreeSet::new();
        require(
            t.acceptance
                .iter()
                .all(|a| !a.trim().is_empty() && ids.insert(a.trim())),
            "invalid_or_duplicate_acceptance",
        )?;
        let verified = t.verified && t.acceptance.iter().all(|a| t.passed_ac.contains(a));
        let n = t.acceptance.len();
        total += n;
        done += usize::from(verified);
        if verified {
            accepted += n;
        }
        let stage = stages.entry(t.stage).or_default();
        stage.0 += 1;
        stage.1 += usize::from(verified);
    }
    let ratio = if total == 0 {
        None
    } else {
        Some(rounded(100.0 * accepted as f64 / total as f64, 2)?)
    };
    let by_stage: BTreeMap<_, _> = stages
        .into_iter()
        .map(|(k, (n, v))| (k, json!({"total":n,"verified":v})))
        .collect();
    Ok(
        json!({"tasks":{"total":count,"verified":done,"remaining":count-done},
        "acceptance":{"total":total,"verified":accepted,"remaining":total-accepted},
        "completion_pct":ratio,"status":if total>0&&accepted==total&&done==count{"COMPLETE"}else{"INCOMPLETE"},
        "priority_basis":"NOT_DECLARED_IN_MISSION","evidence_basis":"LOCAL_OPERATOR_VERIFIED_NOT_PRODUCT_QA","by_stage":by_stage}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    id: String,
    verified: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    id: String,
    enabled: bool,
    available: bool,
}
pub fn readiness(
    enabled: bool,
    dependencies: Vec<Dependency>,
    components: Vec<Component>,
) -> Value {
    let mut blocked: Vec<_> = dependencies
        .into_iter()
        .filter(|d| !d.verified)
        .map(|d| d.id)
        .collect();
    blocked.extend(
        components
            .into_iter()
            .filter(|c| c.enabled && !c.available)
            .map(|c| c.id),
    );
    if !enabled {
        return json!({"ready":false,"reason":"task_disabled","blocked":blocked});
    }
    json!({"ready":blocked.is_empty(),"blocked":blocked})
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leaf {
    verified: bool,
    proofs: Vec<u32>,
}
pub fn milestones(leaves: Vec<Leaf>) -> Result<Value> {
    let points = [0, 20, 40, 60, 80, 100];
    let total = leaves.len();
    let mut counts = [0usize; 6];
    for leaf in leaves {
        require(
            leaf.proofs.iter().all(|p| points.contains(p)),
            "unsupported_milestone",
        )?;
        for (i, p) in points.iter().enumerate() {
            if leaf.verified || (*p != 100 && leaf.proofs.contains(p)) {
                counts[i] += 1;
            }
        }
    }
    Ok(json!(points
        .iter()
        .zip(counts)
        .map(|(p, n)| json!({
            "percent":p,"completed_leaves":n,"total_leaves":total,
            "status":if total>0&&n==total{"complete"}else if n>0{"partial"}else{"pending"}
        }))
        .collect::<Vec<_>>()))
}
