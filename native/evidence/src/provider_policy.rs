//! Pure provider-resource and reservation guards. The caller supplies its
//! provider catalog, verified journal rows and permission facts.
use crate::{common::*, fencing};
use serde_json::{json, Value};

pub(crate) fn positive(v: &Value) -> bool {
    if let Value::Number(n) = v {
        let text = n.to_string();
        !text.starts_with('-') && !text.contains(['.', 'e', 'E']) && text != "0"
    } else {
        false
    }
}
fn optional_positive(v: &Value) -> bool {
    v.is_null() || positive(v)
}
fn allowed(v: &Value, providers: &[String]) -> bool {
    v.as_str().is_some_and(|p| providers.iter().any(|x| x == p))
}
pub(crate) fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(n) => n.as_f64().is_none_or(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
pub fn settings(config: &Value, providers: &[String], fixture: &str) -> Result<()> {
    require(
        allowed(&config["provider"], providers),
        "queue_provider_not_supported",
    )?;
    require(
        [
            "max_seconds",
            "max_output_tokens",
            "max_calls",
            "max_log_bytes",
        ]
        .iter()
        .all(|k| optional_positive(&config[*k])),
        "queue_provider_resource_limit_invalid",
    )?;
    if config["provider"] == fixture {
        require(
            !truthy(&config["live"]) && !truthy(&config["cost_acknowledged"]),
            "queue_provider_fixture_disallows_live",
        )?;
    } else {
        require(
            config["live"] == true && config["cost_acknowledged"] == true,
            "queue_provider_live_cost_ack_required",
        )?;
    }
    require(
        optional_positive(&config["max_parallel"]),
        "queue_provider_parallel_limit_invalid",
    )
}
pub fn session_limits(provider: &Value, maximum: &Value, providers: &[String]) -> Result<()> {
    require(
        allowed(provider, providers) && optional_positive(maximum),
        "auto_session_budget_contract_invalid",
    )
}
pub fn session_budget(
    entries: &[Value],
    provider: &Value,
    maximum: &Value,
    ticket: Option<&Value>,
) -> Result<()> {
    require(
        optional_positive(maximum),
        "auto_session_budget_contract_invalid",
    )?;
    require(
        entries.iter().all(|row| {
            row.is_object() && row["provider"] == *provider && row["max_sessions"] == *maximum
        }),
        "auto_session_budget_revision_change_requires_new_run",
    )?;
    if let Some(ticket) = ticket {
        require(
            maximum.as_u64().is_none_or(|n| (entries.len() as u64) < n),
            "auto_session_run_budget_exhausted",
        )?;
        require(
            ticket["claim_id"].is_string(),
            "auto_session_current_fenced_ticket_required",
        )?;
        require(
            !entries.iter().any(|r| r["claim_id"] == ticket["claim_id"]),
            "auto_session_claim_already_reserved",
        )?;
    }
    Ok(())
}
pub fn auto_config(config: &Value, providers: &[String]) -> Result<()> {
    require(
        config["max_calls"].as_u64() == Some(1)
            && allowed(&config["provider"], providers)
            && config["live"] == true
            && config["cost_acknowledged"] == true,
        "auto_provider_requires_one_authorized_call",
    )
}
pub fn reserved_call(
    entries: &[Value],
    ticket: &Value,
    provider: &Value,
    attempts: &[Value],
) -> Result<()> {
    let mut matching = entries
        .iter()
        .filter(|row| fencing::matches_claim(row, ticket));
    let row = matching
        .next()
        .ok_or("auto_provider_verified_reservation_required")?;
    require(
        matching.next().is_none() && row["provider"] == *provider,
        "auto_provider_verified_reservation_required",
    )?;
    require(
        ticket["ticket"].is_string() && row["ticket_sha256"] == ticket["ticket"],
        "auto_provider_reservation_ticket_drift",
    )?;
    require(
        !attempts.iter().any(|r| {
            r["claim_id"] == ticket["claim_id"] && r["generation"] == ticket["generation"]
        }),
        "auto_provider_one_call_per_claim_exhausted",
    )
}
fn count(v: &Value) -> Option<u64> {
    v.as_u64().filter(|n| *n <= 100_000_000)
}
fn pct(n: u64, d: u64) -> Option<f64> {
    if d == 0 {
        return None;
    }
    let ratio = n as f64 / d as f64 * 100.0;
    format!("{ratio:.2}").parse().ok()
}
pub fn cache_summary(rows: &[Value], unit: &str) -> Value {
    cache_summary_fields(
        rows.iter().map(|r| {
            (
                &r["input_tokens"],
                &r["cached_tokens"],
                &r["cache_write_tokens"],
            )
        }),
        rows.len(),
        unit,
    )
}
pub(crate) fn cache_summary_fields<'a>(
    rows: impl IntoIterator<Item = (&'a Value, &'a Value, &'a Value)>,
    row_count: usize,
    unit: &str,
) -> Value {
    let (mut total, mut cached, mut hits, mut measured, mut writes, mut known_writes) =
        (0u64, 0u64, 0u64, 0usize, 0u64, 0usize);
    for (input, read, write) in rows {
        let (Some(input), Some(read)) = (count(input), count(read)) else {
            continue;
        };
        let write = count(write);
        if read > input || write.is_some_and(|w| read + w > input) {
            continue;
        }
        total += input;
        cached += read;
        hits += u64::from(read > 0);
        measured += 1;
        if let Some(w) = write {
            writes += w;
            known_writes += 1;
        }
    }
    let complete = row_count != 0 && measured == row_count;
    let rate = pct(cached, total);
    json!({"unit":unit,"rows":row_count,"measured_rows":measured,"unknown_rows":row_count-measured,
        "measured_input_tokens":(measured>0).then_some(total),"measured_cached_tokens":(measured>0).then_some(cached),
        "cache_write_tokens":(complete&&known_writes==row_count).then_some(writes),
        "measured_token_hit_pct":rate,"overall_token_hit_pct":if complete{rate}else{None},
        "measured_hit_rows":hits,"overall_row_hit_pct":if complete{pct(hits,row_count as u64)}else{None},
        "invoice_verified":false})
}
