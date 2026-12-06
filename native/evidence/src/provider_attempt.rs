//! Pure attempt-admission guards over the host's verified projection.
use crate::{common::*, provider_policy};
use serde_json::{json, Value};
fn attempts(v: &Value) -> Result<&[Value]> {
    match v {
        Value::Null => Ok(&[]),
        Value::Array(a) => Ok(a),
        _ => Err("queue_provider_attempts_invalid".into()),
    }
}
pub fn stage_ready(row: &Value, queue: &Value, ticket: &Value) -> Result<()> {
    require(
        row == "running" && matches!(queue["status"].as_str(), Some("claimed" | "ready")),
        "queue_provider_requires_claimed_running_task",
    )?;
    require(
        queue["status"] != "claimed"
            || (queue["actor"].is_string() && queue["actor"] == ticket["actor"]),
        "queue_provider_claim_actor_mismatch",
    )
}
pub fn stage(stage: &Value, allowed: &[String], relay_exit: &Value) -> Result<Value> {
    require(
        stage
            .as_str()
            .is_some_and(|s| allowed.iter().any(|a| a == s)),
        "queue_provider_independent_qa_stage_required",
    )?;
    require(
        !provider_policy::truthy(relay_exit),
        "queue_provider_reconciliation_required",
    )?;
    Ok(stage.clone())
}
pub fn fresh(prior: &Value, current: &Value) -> Result<()> {
    require(
        current["id"].is_string() && current["workspace"].is_string(),
        "queue_provider_attempts_invalid",
    )?;
    require(
        !attempts(prior)?
            .iter()
            .any(|a| a["id"] == current["id"] || a["workspace"] == current["workspace"]),
        "queue_provider_retry_reused_model_session",
    )
}
pub fn pending(rows: &Value, generation: &Value) -> Result<bool> {
    require(
        generation.as_u64().is_some(),
        "queue_provider_attempts_invalid",
    )?;
    Ok(attempts(rows)?.iter().any(|a| {
        a["generation"] == *generation
            && !matches!(a["status"].as_str(), Some("declined" | "accepted"))
    }))
}
fn count(rows: &Value) -> Result<(u64, u64)> {
    let groups = rows.as_array().ok_or("queue_provider_attempts_invalid")?;
    let (mut total, mut active) = (0u64, 0u64);
    for group in groups {
        let a = attempts(group)?;
        total += a.len() as u64;
        active += a
            .iter()
            .filter(|r| r["status"] == "prepared_unverified")
            .count() as u64;
    }
    Ok((total, active))
}
pub fn totals(rows: &Value) -> Result<Value> {
    let (total, active) = count(rows)?;
    Ok(json!({"total":total,"active":active}))
}
pub fn cap(count: u64, maximum: &Value, reason: &str) -> Result<()> {
    require(
        maximum.is_null() || provider_policy::positive(maximum),
        "queue_provider_resource_limit_invalid",
    )?;
    require(maximum.as_u64().is_none_or(|n| count < n), reason)
}
