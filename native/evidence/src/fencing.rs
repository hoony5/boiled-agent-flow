//! Pure cooperative fencing checks. Nonces and lock ownership are host inputs.
use crate::common::*;
use serde_json::{json, Value};
const DISPATCH_FIELDS: [&str; 10] = [
    "task",
    "actor",
    "ticket",
    "slot",
    "generation",
    "claim_id",
    "job_id",
    "position",
    "stage",
    "inbox_messages",
];
fn nonce_ok(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn body(ticket: &Value) -> Option<Value> {
    let mut body = ticket.as_object()?.clone();
    body.remove("ticket");
    Some(Value::Object(body))
}
fn canonical_matches(body: &Value, canonical: &str) -> bool {
    crate::strict_json::parse_preserving(canonical.as_bytes(), crate::MAX_INPUT)
        .is_ok_and(|v| v == *body)
}
fn digest_valid(ticket: &Value, canonical: &str) -> bool {
    let Some(body) = body(ticket) else {
        return false;
    };
    let Some(pin) = ticket["ticket"].as_str() else {
        return false;
    };
    canonical_matches(&body, canonical) && sha(canonical.as_bytes()) == pin
}
pub fn new_body(
    queue: &Value,
    task: &Value,
    slot: &str,
    inbox: &Value,
    definition: &Value,
    nonce: &str,
) -> Result<Value> {
    require(nonce_ok(nonce), "relay_fence_identity_invalid")?;
    let generation = match queue.get("relay_generation") {
        None => 1,
        Some(v) => v
            .as_u64()
            .and_then(|n| n.checked_add(1))
            .ok_or("relay_fence_generation_invalid")?,
    };
    require(
        queue.get("job_id").is_some() && queue.get("position").is_some(),
        "relay_fence_queue_invalid",
    )?;
    Ok(
        json!({"task":task,"actor":format!("{slot}-{}",&nonce[..16]),"slot":slot,
        "claim_id":nonce,"generation":generation,"inbox":inbox,"job_id":queue["job_id"],
        "position":queue["position"],"definition_sha256":definition}),
    )
}
pub fn seal(body: &Value, canonical: &str) -> Result<Value> {
    require(
        body.as_object().is_some_and(|m| !m.contains_key("ticket")),
        "relay_fence_identity_invalid",
    )?;
    require(
        canonical_matches(body, canonical),
        "relay_fence_ticket_integrity_invalid",
    )?;
    let mut out = body.clone();
    out["ticket"] = json!(sha(canonical.as_bytes()));
    Ok(out)
}
pub fn matches_claim(row: &Value, ticket: &Value) -> bool {
    ticket["task"].is_string()
        && ticket["claim_id"].is_string()
        && ticket["generation"].is_u64()
        && row["task_id"] == ticket["task"]
        && row["claim_id"] == ticket["claim_id"]
        && row["generation"] == ticket["generation"]
}
pub fn has_assignment(row: &Value) -> bool {
    let q = &row["stage_queue"];
    row["status"] == "running"
        && q["status"] == "claimed"
        && q["relay_fenced"] == true
        && q["relay_assignment"].is_object()
}
fn validate_exit(queue: &Value, ticket: &Value) -> Result<()> {
    let exited = &queue["relay_exit"];
    if exited.is_null() {
        return Ok(());
    }
    require(
        exited.is_object()
            && ticket.is_object()
            && exited["generation"] == ticket["generation"]
            && exited["claim_id"] == ticket["claim_id"]
            && queue["status"] == "blocked",
        "relay_fence_unverified_quarantine_state",
    )
}
pub fn validate(queue: &Value, ticket: &Value, canonical: &str) -> Result<()> {
    if queue["relay_fenced"] != true {
        return Ok(());
    }
    let generation = queue["relay_generation"]
        .as_u64()
        .ok_or("relay_fence_generation_invalid")?;
    validate_exit(queue, ticket)?;
    if ticket.is_null() {
        return Ok(());
    }
    require(
        ticket["generation"].as_u64() == Some(generation),
        "relay_fence_generation_mismatch",
    )?;
    let identity = match (ticket["claim_id"].as_str(), ticket["slot"].as_str()) {
        (Some(nonce), Some(slot)) if nonce_ok(nonce) => {
            ticket["actor"] == format!("{slot}-{}", &nonce[..16])
        }
        _ => false,
    };
    require(identity, "relay_fence_identity_invalid")?;
    require(
        digest_valid(ticket, canonical),
        "relay_fence_ticket_integrity_invalid",
    )
}
pub fn is_current(queue: &Value, ticket: &Value, canonical: &str) -> bool {
    let current = &queue["relay_assignment"];
    if !ticket.is_object() || !digest_valid(current, canonical) {
        return false;
    }
    if ticket == current {
        return true;
    }
    if !ticket.as_object().is_some_and(|m| {
        m.len() == DISPATCH_FIELDS.len() && DISPATCH_FIELDS.iter().all(|k| m.contains_key(*k))
    }) {
        return false;
    }
    if DISPATCH_FIELDS[..8]
        .iter()
        .any(|k| ticket[*k] != current[*k])
    {
        return false;
    }
    ticket["inbox_messages"] == current["inbox"]
        && queue["stages"]
            .as_array()
            .is_some_and(|s| s.iter().any(|x| x.get("id") == ticket.get("stage")))
}
pub fn require_actor(queue: &Value, actor: &Value) -> Result<()> {
    require(
        queue["relay_fenced"] != true
            || (actor.is_string() && *actor == queue["relay_assignment"]["actor"]),
        "relay_fence_stale_actor_ack",
    )
}
