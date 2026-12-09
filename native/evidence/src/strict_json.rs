//! Strict, bounded JSON and Python-compatible compact canonical bytes.
//! Integer precision is retained. Finite binary64 numbers use shortest,
//! nearest-even decimal spelling and the legacy exponent convention.
use crate::common::*;
use serde_json::Value;

const MAX_BYTES: usize = 10_000_000;
pub use boiled_json_input::parse as parse_preserving;
use boiled_json_input::MAX_DEPTH;
pub fn parse(raw: &[u8]) -> Result<Value> {
    boiled_json_input::canonical_input(raw, MAX_BYTES)
}
pub fn object(raw: &[u8]) -> Result<Value> {
    let value = parse(raw)?;
    require(value.is_object(), "json_must_be_object")?;
    Ok(value)
}
fn significant(raw: &str) -> usize {
    let mantissa = raw.trim_start_matches('-').split('e').next().unwrap();
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    digits
        .trim_start_matches('0')
        .trim_end_matches('0')
        .len()
        .max(1)
}
pub fn float(x: f64) -> Result<String> {
    require(x.is_finite(), "nonfinite_json_number")?;
    let raw = format!("{x:?}");
    if x == 0.0 {
        return Ok(raw);
    }
    // Rust shortest formatting can pick the upper of two equidistant
    // roundtrippable decimals. Python chooses the even digit. At the same
    // significant precision, fixed-precision formatting rounds nearest-even.
    let corrected = format!("{:.*e}", significant(&raw) - 1, x);
    let chosen = if corrected
        .parse::<f64>()
        .is_ok_and(|v| v.to_bits() == x.to_bits())
    {
        corrected
    } else {
        format!("{x:e}")
    };
    let (mantissa, exponent) = chosen.split_once('e').ok_or("invalid_float_format")?;
    let exponent: i32 = exponent.parse().map_err(|_| "invalid_float_format")?;
    if !(-4..16).contains(&exponent) {
        return Ok(format!(
            "{}e{}{:02}",
            mantissa,
            if exponent < 0 { "-" } else { "+" },
            exponent.abs()
        ));
    }
    Ok(fixed(mantissa, exponent))
}
fn fixed(mantissa: &str, exponent: i32) -> String {
    let mut digits = mantissa.trim_start_matches('-').replace('.', "");
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let offset = exponent + 1;
    let mut out = if mantissa.starts_with('-') {
        "-".to_owned()
    } else {
        String::new()
    };
    if offset <= 0 {
        out.push_str("0.");
        out.push_str(&"0".repeat((-offset) as usize));
        out.push_str(&digits);
    } else if offset as usize >= digits.len() {
        out.push_str(&digits);
        out.push_str(&"0".repeat(offset as usize - digits.len()));
        out.push_str(".0");
    } else {
        let n = offset as usize;
        out.push_str(&digits[..n]);
        out.push('.');
        out.push_str(&digits[n..]);
    }
    out
}
fn string(out: &mut Vec<u8>, value: &str) -> Result<()> {
    serde_json::to_writer(out, value).map_err(|_| "invalid_json_string".into())
}
fn write(value: &Value, out: &mut Vec<u8>, depth: usize) -> Result<()> {
    require(depth <= MAX_DEPTH, "json_nesting_limit")?;
    match value {
        Value::Null => out.extend(b"null"),
        Value::Bool(v) => out.extend(if *v { &b"true"[..] } else { &b"false"[..] }),
        Value::String(s) => string(out, s)?,
        Value::Number(n) => {
            let raw = n.to_string();
            if raw.contains(['.', 'e', 'E']) {
                out.extend(float(n.as_f64().ok_or("nonfinite_json_number")?)?.as_bytes());
            } else {
                out.extend(raw.as_bytes());
            }
        }
        Value::Array(xs) => {
            out.push(b'[');
            for (i, x) in xs.iter().enumerate() {
                if i != 0 {
                    out.push(b',');
                }
                write(x, out, depth + 1)?;
            }
            out.push(b']');
        }
        Value::Object(xs) => {
            out.push(b'{');
            // serde_json's default map is sorted. Explicit sorting makes the
            // canonical contract independent of feature unification.
            let mut keys: Vec<_> = xs.keys().collect();
            keys.sort_unstable();
            for (i, key) in keys.into_iter().enumerate() {
                if i != 0 {
                    out.push(b',');
                }
                string(out, key)?;
                out.push(b':');
                write(&xs[key], out, depth + 1)?;
            }
            out.push(b'}');
        }
    }
    Ok(())
}
pub fn canonical(value: &Value) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    write(value, &mut out, 0)?;
    require(out.len() <= MAX_BYTES, "json_byte_limit")?;
    Ok(out)
}
pub fn canonical_bytes(raw: &[u8]) -> Result<Vec<u8>> {
    canonical(&parse(raw)?)
}
