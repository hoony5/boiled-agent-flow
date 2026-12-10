//! Exact decimal cost estimates over caller-supplied tariffs, not invoices.
use crate::common::*;
use serde_json::{json, Value};

// Prices are USD per million tokens, supplied as decimal strings. Represent
// each as integer billionths of USD per million. Costs are rounded to eight
// decimal places only once (ties to even), matching the legacy Decimal path.
const SCALE: i128 = 1_000_000_000;
const ROUND_DIVISOR: i128 = 10_000_000;
fn count(v: &Value) -> Option<u64> {
    v.as_u64().filter(|n| *n <= 100_000_000)
}
fn decimal_rate(raw: &str) -> Result<i128> {
    let (whole, frac) = raw.split_once('.').unwrap_or((raw, ""));
    require(
        !whole.is_empty()
            && whole.len() <= 9
            && frac.len() <= 9
            && whole
                .bytes()
                .chain(frac.bytes())
                .all(|b| b.is_ascii_digit()),
        "invalid_tariff_decimal",
    )?;
    let whole = whole
        .parse::<i128>()
        .map_err(|_| "invalid_tariff_decimal")?;
    let frac_num = if frac.is_empty() {
        0
    } else {
        frac.parse::<i128>().map_err(|_| "invalid_tariff_decimal")?
    };
    Ok(whole * SCALE + frac_num * 10i128.pow(9 - frac.len() as u32))
}
fn rates(v: &Value) -> Result<Option<[i128; 5]>> {
    if v.is_null() {
        return Ok(None);
    }
    let raw = v
        .as_array()
        .filter(|a| a.len() == 5)
        .ok_or("invalid_tariff_decimal")?;
    let mut out = [0; 5];
    for (i, x) in raw.iter().enumerate() {
        out[i] = decimal_rate(x.as_str().ok_or("invalid_tariff_decimal")?)?;
    }
    Ok(Some(out))
}
fn usd(value: i128) -> f64 {
    let mag = value.abs();
    let mut rounded = mag / ROUND_DIVISOR;
    let rem = mag % ROUND_DIVISOR;
    if rem * 2 > ROUND_DIVISOR || (rem * 2 == ROUND_DIVISOR && rounded % 2 == 1) {
        rounded += 1;
    }
    let result = format!("{}.{:08}", rounded / 100_000_000, rounded % 100_000_000)
        .parse::<f64>()
        .expect("bounded decimal");
    if value < 0 {
        -result
    } else {
        result
    }
}
struct Usage {
    input: Option<u64>,
    output: Option<u64>,
    cached: Option<u64>,
    write: Option<u64>,
    short: Option<u64>,
    long: Option<u64>,
    reasoning: Option<u64>,
}
impl Usage {
    fn from(raw: &Value) -> Self {
        let d = &raw["input_tokens_details"];
        let w = &d["cache_write_tokens_details"];
        Self {
            input: count(&raw["input_tokens"]),
            output: count(&raw["output_tokens"]),
            cached: count(&d["cached_tokens"]),
            write: count(&d["cache_write_tokens"]),
            short: count(&w["ttl_30m_tokens"]),
            long: count(&w["ttl_12h_tokens"]),
            reasoning: count(&raw["output_tokens_details"]["reasoning_tokens"]),
        }
    }
    fn cache_rate(&self) -> Option<f64> {
        let (cached, total) = (self.cached?, self.input?);
        if total == 0 || cached > total || self.write.is_some_and(|w| cached + w > total) {
            return None;
        }
        format!("{:.2}", cached as f64 / total as f64 * 100.0)
            .parse()
            .ok()
    }
    fn split(&self, ttl: &str) -> Option<(u64, u64)> {
        let write = self.write?;
        if write == 0 {
            return Some((0, 0));
        }
        if let (Some(s), Some(l)) = (self.short, self.long) {
            return (s + l == write).then_some((s, l));
        }
        match ttl {
            "30m" => Some((write, 0)),
            "12h" => Some((0, write)),
            _ => None,
        }
    }
    fn base(&self, elapsed: &Value) -> Value {
        json!({"input_tokens":self.input,"output_tokens":self.output,"reasoning_tokens":self.reasoning,
            "cached_tokens":self.cached,"cache_write_tokens":self.write,"cache_write_30m_tokens":self.short,
            "cache_write_12h_tokens":self.long,"observed":self.input.is_some()&&self.output.is_some(),
            "cache_hit_pct":self.cache_rate(),"elapsed_ms":elapsed})
    }
}
fn estimate(u: &Usage, p: Option<[i128; 5]>, ttl: &str) -> Value {
    let (Some(p), Some(input), Some(output), Some(read), Some(write)) =
        (p, u.input, u.output, u.cached, u.write)
    else {
        return unknown("NOT_VERIFIED");
    };
    if read + write > input {
        return unknown("NOT_VERIFIED");
    }
    let Some((short, long)) = u.split(ttl) else {
        return unknown("CACHE_TTL_UNKNOWN");
    };
    let ordinary = input - read - write;
    let input_cost =
        ordinary as i128 * p[0] + read as i128 * p[1] + short as i128 * p[2] + long as i128 * p[3];
    let output_cost = output as i128 * p[4];
    json!({"estimated_total_usd":usd(input_cost+output_cost),"estimated_input_usd":usd(input_cost),
        "estimated_output_usd":usd(output_cost),"estimated_saving_vs_uncached_usd":usd(input as i128*p[0]-input_cost),
        "estimate_status":"STANDARD_TEXT_PUBLIC_RATE_ESTIMATE"})
}
fn unknown(status: &str) -> Value {
    json!({"estimated_total_usd":null,"estimate_status":status})
}
pub fn summarize(raw: &Value, tariff: &Value, ttl: &str, elapsed: &Value) -> Result<Value> {
    let u = Usage::from(raw);
    let p = rates(tariff)?;
    let mut out = u.base(elapsed);
    let Value::Object(estimate) = estimate(&u, p, ttl) else {
        unreachable!()
    };
    out.as_object_mut().unwrap().extend(estimate);
    Ok(out)
}
