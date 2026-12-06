//! Strict, bounded JSON and Python-compatible compact canonical bytes.
//! Integer precision is retained. Finite binary64 numbers use shortest,
//! nearest-even decimal spelling and the legacy exponent convention.
use crate::common::*;
use serde_json::{Map, Number, Value};
use std::str::FromStr;

const MAX_DEPTH: usize = 128;
const MAX_INTEGER_DIGITS: usize = 4300;
const MAX_BYTES: usize = 10_000_000;
struct Parser<'a> {
    raw: &'a [u8],
    at: usize,
}
impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.raw.get(self.at).copied()
    }
    fn space(&mut self) {
        while self
            .peek()
            .is_some_and(|c| matches!(c, b' ' | b'\r' | b'\n' | b'\t'))
        {
            self.at += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.space();
        if self.peek() == Some(c) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, c: u8) -> Result<()> {
        require(self.eat(c), "invalid_json")
    }
    fn literal(&mut self, word: &[u8], v: Value) -> Result<Value> {
        require(self.raw[self.at..].starts_with(word), "invalid_json")?;
        self.at += word.len();
        Ok(v)
    }
    fn string(&mut self) -> Result<String> {
        self.space();
        require(self.peek() == Some(b'"'), "invalid_json")?;
        let start = self.at;
        self.at += 1;
        while let Some(ch) = self.peek() {
            self.at += 1;
            match ch {
                b'"' => {
                    return serde_json::from_slice(&self.raw[start..self.at])
                        .map_err(|_| "invalid_json".into())
                }
                b'\\' => {
                    require(self.peek().is_some(), "invalid_json")?;
                    self.at += 1;
                }
                0..=31 => return Err("invalid_json".into()),
                _ => {}
            }
        }
        Err("invalid_json".into())
    }
    fn number(&mut self) -> Result<Value> {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|x| x.is_ascii_digit() || matches!(x, b'-' | b'+' | b'.' | b'e' | b'E'))
        {
            self.at += 1;
        }
        let raw = std::str::from_utf8(&self.raw[start..self.at]).map_err(|_| "invalid_json")?;
        let n = Number::from_str(raw).map_err(|_| "invalid_json")?;
        if raw.contains(['.', 'e', 'E']) {
            let number = raw.parse::<f64>().map_err(|_| "nonfinite_json_number")?;
            require(number.is_finite(), "nonfinite_json_number")?;
            // Parse finite floats to their exact host binary64 semantics, not
            // the input's arbitrary decimal precision.
            Ok(Value::Number(
                Number::from_f64(number).ok_or("nonfinite_json_number")?,
            ))
        } else {
            require(
                raw.trim_start_matches('-').len() <= MAX_INTEGER_DIGITS,
                "json_integer_limit",
            )?;
            Ok(Value::Number(if raw == "-0" { Number::from(0) } else { n }))
        }
    }
    fn object(&mut self, depth: usize) -> Result<Value> {
        self.expect(b'{')?;
        let mut map = Map::new();
        if self.eat(b'}') {
            return Ok(Value::Object(map));
        }
        loop {
            let key = self.string()?;
            self.expect(b':')?;
            require(!map.contains_key(&key), "duplicate_json_field")?;
            map.insert(key, self.value(depth + 1)?);
            if self.eat(b'}') {
                break;
            }
            self.expect(b',')?;
        }
        Ok(Value::Object(map))
    }
    fn array(&mut self, depth: usize) -> Result<Value> {
        self.expect(b'[')?;
        let mut out = Vec::new();
        if self.eat(b']') {
            return Ok(Value::Array(out));
        }
        loop {
            out.push(self.value(depth + 1)?);
            if self.eat(b']') {
                break;
            }
            self.expect(b',')?;
        }
        Ok(Value::Array(out))
    }
    fn value(&mut self, depth: usize) -> Result<Value> {
        require(depth <= MAX_DEPTH, "json_nesting_limit")?;
        self.space();
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(Value::String),
            Some(b't') => self.literal(b"true", Value::Bool(true)),
            Some(b'f') => self.literal(b"false", Value::Bool(false)),
            Some(b'n') => self.literal(b"null", Value::Null),
            Some(b'N' | b'I') => Err("nonfinite_json_number".into()),
            Some(b'-') if self.raw[self.at..].starts_with(b"-Infinity") => {
                Err("nonfinite_json_number".into())
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err("invalid_json".into()),
        }
    }
}
pub fn parse(raw: &[u8]) -> Result<Value> {
    require(raw.len() <= MAX_BYTES, "json_byte_limit")?;
    let mut p = Parser { raw, at: 0 };
    let value = p.value(0)?;
    p.space();
    require(p.at == raw.len(), "invalid_json")?;
    Ok(value)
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
