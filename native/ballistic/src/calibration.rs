//! Evidence-pinned calibration with explicit train/holdout separation.
use crate::common::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub run_id: String,
    pub task_id: String,
    pub cohort: String,
    pub source_sha256: String,
    pub declared: Bounds,
    pub observed_ms: u64,
}
impl Sample {
    fn validate(&self) -> Result<()> {
        require(
            !self.run_id.is_empty()
                && !self.task_id.is_empty()
                && !self.cohort.is_empty()
                && valid_digest(&self.source_sha256)
                && self.declared.upper.is_some(),
            "invalid_calibration_sample",
        )?;
        self.declared.validate()
    }
    fn residuals(&self) -> (u64, u64) {
        (
            self.declared.lower.saturating_sub(self.observed_ms),
            self.observed_ms
                .saturating_sub(self.declared.upper.unwrap()),
        )
    }
    fn residual(&self) -> u64 {
        let (l, u) = self.residuals();
        l.max(u)
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Correction {
    pub lower_expansion_ms: u64,
    pub upper_expansion_ms: u64,
}
pub fn adjusted(bounds: Bounds, correction: Option<Correction>) -> Result<Bounds> {
    bounds.validate()?;
    if let Some(c) = correction {
        Ok(Bounds {
            lower: bounds.lower.saturating_sub(c.lower_expansion_ms),
            upper: bounds
                .upper
                .map(|u| add(u, c.upper_expansion_ms))
                .transpose()?,
        })
    } else {
        Ok(bounds)
    }
}
fn unique(samples: Vec<Sample>, cohort: &str) -> Result<Vec<Sample>> {
    let mut rows = BTreeMap::<(String, String), Sample>::new();
    let mut sources = BTreeMap::<String, String>::new();
    for s in samples {
        s.validate()?;
        require(s.cohort == cohort, "calibration_cohort_mismatch")?;
        let previous = sources
            .entry(s.source_sha256.clone())
            .or_insert(s.run_id.clone());
        require(
            *previous == s.run_id,
            "calibration_source_identity_conflict",
        )?;
        let key = (s.run_id.clone(), s.task_id.clone());
        require(
            rows.get(&key).is_none_or(|old| *old == s),
            "calibration_duplicate_conflict",
        )?;
        rows.insert(key, s);
    }
    Ok(rows.into_values().collect())
}
fn runs(rows: &[Sample]) -> BTreeSet<&str> {
    rows.iter().map(|s| s.run_id.as_str()).collect()
}
fn sources(rows: &[Sample]) -> BTreeSet<&str> {
    rows.iter().map(|s| s.source_sha256.as_str()).collect()
}
fn coverage(rows: &[Sample], c: Option<Correction>) -> Result<Value> {
    let mut covered = 0;
    let mut outside = 0;
    for s in rows {
        let b = adjusted(s.declared, c)?;
        let d = b
            .lower
            .saturating_sub(s.observed_ms)
            .max(s.observed_ms.saturating_sub(b.upper.unwrap()));
        if d == 0 {
            covered += 1;
        }
        outside = add(outside, d)?;
    }
    Ok(
        json!({"count":rows.len(),"covered":covered,"total_outside_ms":outside,"distinct_run_ids":runs(rows).len()}),
    )
}
fn expansion(rows: &[Sample]) -> Correction {
    let mut c = Correction {
        lower_expansion_ms: 0,
        upper_expansion_ms: 0,
    };
    for s in rows {
        let (l, u) = s.residuals();
        c.lower_expansion_ms = c.lower_expansion_ms.max(l);
        c.upper_expansion_ms = c.upper_expansion_ms.max(u);
    }
    c
}
fn base(train: &[Sample], test: &[Sample], cohort: &str) -> Result<Value> {
    let c = (runs(train).len() >= 2 && !test.is_empty()).then(|| expansion(train));
    Ok(
        json!({"schema_version":"ballistic-calibration.v1","cohort":cohort,
        "status":if c.is_some(){"DESCRIPTIVE_HOLDOUT"}else{"INSUFFICIENT_EVIDENCE"},
        "correction":c,"training":coverage(train,None)?,"holdout_baseline":coverage(test,None)?,
        "holdout_adjusted":coverage(test,c)?}),
    )
}
fn scores(rows: &[Sample]) -> Vec<u64> {
    let mut per_run = BTreeMap::<&str, u64>::new();
    for s in rows {
        let r = per_run.entry(&s.run_id).or_default();
        *r = (*r).max(s.residual());
    }
    let mut values: Vec<_> = per_run.into_values().collect();
    values.sort_unstable();
    values
}
fn width(rows: &[Sample], c: Option<Correction>) -> Result<u64> {
    rows.iter().try_fold(0, |total, s| {
        let b = adjusted(s.declared, c)?;
        add(total, b.upper.unwrap() - b.lower)
    })
}
fn run_coverage(rows: &[Sample], max: u64) -> Value {
    let values = scores(rows);
    json!({"count":values.len(),"covered":values.iter().filter(|x|**x<=max).count()})
}
fn ranked(train: &[Sample], test: &[Sample], cohort: &str, target: u64) -> Result<Value> {
    require(target > 0 && target < 1000, "invalid_calibration_target")?;
    let scores = scores(train);
    let rank = (add(scores.len() as u64, 1)?
        .checked_mul(target)
        .ok_or("duration_overflow")?)
    .div_ceil(1000);
    let c = if rank <= scores.len() as u64 && !test.is_empty() {
        let e = scores[rank as usize - 1];
        Some(Correction {
            lower_expansion_ms: e,
            upper_expansion_ms: e,
        })
    } else {
        None
    };
    Ok(
        json!({"schema_version":"ballistic-ranked-calibration.v1","cohort":cohort,
        "status":if c.is_some() {"DESCRIPTIVE_RANK_HOLDOUT"} else {"INSUFFICIENT_RANK_EVIDENCE"},
        "correction":c,"target_per_mille":target,"rank":rank,"training":coverage(train,None)?,
        "holdout_baseline":coverage(test,None)?,"holdout_adjusted":c.map(|x|coverage(test,Some(x))).transpose()?,
        "holdout_total_width_ms":{"baseline":width(test,None)?,"adjusted":c.map(|x|width(test,Some(x))).transpose()?},
        "holdout_run_coverage":{"baseline":run_coverage(test,0),"adjusted":c.map(|x|run_coverage(test,x.upper_expansion_ms))},
        "exchangeability_verified":false}),
    )
}
pub fn fit(
    training: Vec<Sample>,
    holdout: Vec<Sample>,
    cohort: &str,
    target: Option<u64>,
) -> Result<Value> {
    require(!cohort.is_empty(), "calibration_cohort_required")?;
    let train = unique(training, cohort)?;
    let test = unique(holdout, cohort)?;
    require(
        runs(&train).is_disjoint(&runs(&test)),
        "calibration_run_leakage",
    )?;
    require(
        sources(&train).is_disjoint(&sources(&test)),
        "calibration_source_leakage",
    )?;
    let mut report = if let Some(t) = target {
        ranked(&train, &test, cohort, t)?
    } else {
        base(&train, &test, cohort)?
    };
    report["statistical_confidence"] = Value::Null;
    report["automatic_plan_revision"] = json!(false);
    report["training_sha256"] = json!(digest(&json!(train)));
    report["holdout_sha256"] = json!(digest(&json!(test)));
    Ok(report)
}
