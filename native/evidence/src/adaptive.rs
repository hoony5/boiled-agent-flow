//! Generic model routing over a host-supplied frozen policy.
//! A route is advice, never execution authorization.
use crate::common::*;
use serde_json::{json, Value};

fn tier(current: &str, models: &[String], legacy: &str, review: &str) -> Option<usize> {
    if current == review {
        Some(models.len())
    } else if current == legacy {
        models.len().checked_sub(1)
    } else {
        models.iter().position(|m| m == current)
    }
}
fn valid_count(value: &Value) -> bool {
    value.as_number().is_some_and(|n| {
        let s = n.to_string();
        s.bytes().all(|b| b.is_ascii_digit()) && s != "0"
    })
}
pub fn route(v: &Value) -> Result<Value> {
    let models: Vec<String> = decode(v["models"].clone())?;
    let legacy = fields(v, "legacy")?;
    let review = fields(v, "review")?;
    let unique: std::collections::BTreeSet<_> = models.iter().collect();
    require(
        !models.is_empty()
            && unique.len() == models.len()
            && legacy != review
            && !models.iter().any(|m| m == legacy || m == review),
        "adaptive_model_policy_invalid",
    )?;
    let current = v["current"]
        .as_str()
        .ok_or("adaptive_ladder_invalid_counter")?;
    let at = tier(current, &models, legacy, review).ok_or("adaptive_ladder_invalid_counter")?;
    let attempts = &v["attempts"];
    require(valid_count(attempts), "adaptive_ladder_invalid_counter")?;
    if v["mode"] == "count" {
        require(at < models.len(), "adaptive_ladder_invalid_counter")?;
        let max = v["max_attempts"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or("adaptive_ladder_invalid_counter")?;
        let (action, target) = if v["blocked"] == true {
            ("hold", None)
        } else if attempts.as_u64().is_some_and(|n| n < max) {
            ("repeat", Some(current))
        } else if at + 1 < models.len() {
            ("upgrade", Some(models[at + 1].as_str()))
        } else {
            ("escalate_to_director", None)
        };
        return Ok(
            json!({"action":action,"model":target,"reasoning_effort":"high","current_model":current,
            "attempts_at_tier":attempts,"max_attempts_per_tier":max,"needs_new_fenced_attempt":target.is_some()}),
        );
    }
    require(v["mode"] == "cause", "adaptive_model_policy_invalid")?;
    let failure = v["failure_mode"]
        .as_str()
        .ok_or("adaptive_grade_failure_mode_invalid")?;
    let same = v["same_evidence"]
        .as_bool()
        .ok_or("adaptive_grade_failure_mode_invalid")?;
    let hold = matches!(
        failure,
        "external_blocker" | "contract_change" | "unclassified"
    );
    require(
        hold || matches!(
            failure,
            "localized_test_failure"
                | "transient_generation_failure"
                | "reasoning_gap"
                | "repeated_same_failure"
                | "cross_module_conflict"
        ),
        "adaptive_grade_failure_mode_invalid",
    )?;
    let mut effort = v["effort"]
        .as_str()
        .filter(|s| matches!(*s, "low" | "medium" | "high"))
        .ok_or("adaptive_effort_not_supported")?;
    let canonical = models.get(at).map_or(review, String::as_str);
    let (action, target) = if hold {
        ("hold", None)
    } else if matches!(
        failure,
        "localized_test_failure" | "transient_generation_failure"
    ) && !same
    {
        ("repeat", Some(canonical))
    } else if effort != "high" && failure != "cross_module_conflict" {
        effort = if effort == "low" { "medium" } else { "high" };
        ("increase_effort", Some(canonical))
    } else if at + 1 < models.len() {
        effort = "high";
        ("upgrade", Some(models[at + 1].as_str()))
    } else {
        ("escalate_to_director", None)
    };
    Ok(
        json!({"action":action,"model":target,"reasoning_effort":effort,"current_model":current,
        "attempts_at_tier":attempts,"failure_mode":failure,"same_failure_evidence":same,
        "routing_policy":"failure_cause_v3","needs_new_fenced_attempt":target.is_some()}),
    )
}
