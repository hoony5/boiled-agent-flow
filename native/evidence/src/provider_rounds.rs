//! Per-round usage projection and batched aggregate receipts. No tariff
//! lookup, network calls, credential handling or invoice claims.
use crate::{common::*, provider_cost, provider_policy};
use serde_json::{json, Number, Value};
use std::str::FromStr;

enum Integer {
    Small(u64),
    Wide(String),
}
fn integer(v: &Value) -> Option<Integer> {
    let n = v.as_number()?;
    if let Some(n) = n.as_u64() {
        return Some(Integer::Small(n));
    }
    let text = n.to_string();
    if text == "-0" {
        return Some(Integer::Small(0));
    }
    (!text.contains(['.', 'e', 'E']) && !text.starts_with('-')).then_some(Integer::Wide(text))
}
fn count(v: &Value) -> Value {
    if integer(v).is_some() {
        v.clone()
    } else {
        Value::Null
    }
}
pub fn call_usage(usage: &Value, stream: &Value) -> Value {
    let input = &usage["input_tokens_details"];
    let writes = &input["cache_write_tokens_details"];
    json!({"input_tokens":count(&usage["input_tokens"]),"output_tokens":count(&usage["output_tokens"]),
        "stream_event_count":stream["event_count"],"cached_input_tokens":count(&input["cached_tokens"]),
        "cache_write_tokens":count(&input["cache_write_tokens"]),
        "cache_write_30m_tokens":count(&writes["ttl_30m_tokens"]),
        "cache_write_12h_tokens":count(&writes["ttl_12h_tokens"]),
        "reasoning_tokens":count(&usage["output_tokens_details"]["reasoning_tokens"])})
}
// Preserve Python integer totals without introducing a numeric clamp. Each
// digit is at most nine, so the addition cannot overflow.
fn add(total: &mut Vec<u8>, s: &str) {
    let mut carry = 0u8;
    for (i, b) in s.bytes().rev().enumerate() {
        if total.len() == i {
            total.push(0);
        }
        let n = total[i] + b - b'0' + carry;
        total[i] = n % 10;
        carry = n / 10;
    }
    let mut i = s.len();
    while carry != 0 {
        if total.len() == i {
            total.push(0);
        }
        let n = total[i] + carry;
        total[i] = n % 10;
        carry = n / 10;
        i += 1;
    }
}
fn sum(rows: &[Value], field: &str) -> Value {
    let mut total = 0u128;
    let mut large: Option<Vec<u8>> = None;
    for row in rows {
        let Some(n) = integer(&row[field]) else {
            return Value::Null;
        };
        if large.is_none() {
            let small = match &n {
                Integer::Small(v) => Some(*v as u128),
                Integer::Wide(v) => v.parse::<u128>().ok(),
            };
            if let Some(next) = small.and_then(|v| total.checked_add(v)) {
                total = next;
                continue;
            }
        }
        let digits = large.get_or_insert_with(|| {
            let mut digits = vec![0];
            add(&mut digits, &total.to_string());
            digits
        });
        match n {
            Integer::Small(v) => add(digits, &v.to_string()),
            Integer::Wide(v) => add(digits, &v),
        }
    }
    if let Some(digits) = large {
        let text: String = digits
            .into_iter()
            .rev()
            .map(|x| (x + b'0') as char)
            .collect();
        Value::Number(Number::from_str(&text).expect("integer sum"))
    } else {
        Value::Number(Number::from_u128(total).expect("integer sum"))
    }
}
pub fn raw_usage(rows: &[Value]) -> Value {
    json!({"input_tokens":sum(rows,"input_tokens"),"output_tokens":sum(rows,"output_tokens"),
        "input_tokens_details":{"cached_tokens":sum(rows,"cached_input_tokens"),"cache_write_tokens":sum(rows,"cache_write_tokens"),
            "cache_write_tokens_details":{"ttl_30m_tokens":sum(rows,"cache_write_30m_tokens"),
                "ttl_12h_tokens":sum(rows,"cache_write_12h_tokens")}},
        "output_tokens_details":{"reasoning_tokens":sum(rows,"reasoning_tokens")}})
}
pub fn stream(rows: &[Value]) -> Value {
    json!({"transport":"sse","rounds":rows.len(),"event_count":sum(rows,"stream_event_count"),
        "summary_scope":"round_counts_only_no_hidden_reasoning"})
}
pub fn summarize(rows: &[Value], tariff: &Value, ttl: &str, elapsed: &Value) -> Result<Value> {
    let mut usage = provider_cost::summarize(&raw_usage(rows), tariff, ttl, elapsed)?;
    usage["model_calls"] = json!(rows.len());
    usage["provider_rounds_observed"] = json!(rows.len());
    usage["cache"] = provider_policy::cache_summary_fields(
        rows.iter().map(|r| {
            (
                &r["input_tokens"],
                &r["cached_input_tokens"],
                &r["cache_write_tokens"],
            )
        }),
        rows.len(),
        "provider_round",
    );
    usage["provider_invoice_verified"] = json!(false);
    Ok(Value::Object(
        [("usage".into(), usage), ("stream".into(), stream(rows))]
            .into_iter()
            .collect(),
    ))
}
pub fn cost_batch(rows: &[Value]) -> Result<Value> {
    Ok(Value::Array(
        rows.iter()
            .map(|r| {
                provider_cost::summarize(
                    &r["usage"],
                    &r["tariff"],
                    fields(r, "ttl")?,
                    &r["elapsed_ms"],
                )
            })
            .collect::<Result<_>>()?,
    ))
}
