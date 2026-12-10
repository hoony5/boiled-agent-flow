//! Shared bounded JSON parser. The consuming crate controls number features.
use serde_json::{Map, Number, Value};
use std::str::FromStr;

type Result<T> = std::result::Result<T, String>;
pub const MAX_DEPTH: usize = 128;
const MAX_INTEGER_DIGITS: usize = 4300;

fn require(ok: bool, reason: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(reason.into())
    }
}

// Exact small integer syntax is a subset of the legacy Number::from_str
// grammar. Keep all other forms (including -0, exponent, leading zero,
// overflow and malformed tokens) on the original parser path.
#[cfg(feature = "arbitrary_precision_fast_path")]
fn small_integer(raw: &str) -> Option<Number> {
    let (negative, digits) = match raw.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, raw),
    };
    if digits.is_empty() || digits.len() > 20 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if digits.starts_with('0') && (negative || digits.len() != 1) {
        return None;
    }
    if negative {
        raw.parse::<i64>().ok().map(Number::from)
    } else {
        raw.parse::<u64>().ok().map(Number::from)
    }
}

struct Parser<'a> {
    raw: &'a [u8],
    at: usize,
    canonical_numbers: bool,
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
        let mut escaped = false;
        while let Some(ch) = self.peek() {
            self.at += 1;
            match ch {
                b'"' => {
                    return if escaped {
                        serde_json::from_slice(&self.raw[start..self.at])
                            .map_err(|_| "invalid_json".into())
                    } else {
                        std::str::from_utf8(&self.raw[start + 1..self.at - 1])
                            .map(str::to_owned)
                            .map_err(|_| "invalid_json".into())
                    }
                }
                b'\\' => {
                    escaped = true;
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
        #[cfg(feature = "arbitrary_precision_fast_path")]
        if let Some(n) = small_integer(raw) {
            return Ok(Value::Number(n));
        }
        let n = Number::from_str(raw).map_err(|_| "invalid_json")?;
        if !self.canonical_numbers {
            return Ok(Value::Number(n));
        }
        if raw.contains(['.', 'e', 'E']) {
            let number = raw.parse::<f64>().map_err(|_| "nonfinite_json_number")?;
            require(number.is_finite(), "nonfinite_json_number")?;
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
            match map.entry(key) {
                serde_json::map::Entry::Occupied(_) => return Err("duplicate_json_field".into()),
                serde_json::map::Entry::Vacant(entry) => {
                    entry.insert(self.value(depth + 1)?);
                }
            }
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
fn parse_with(raw: &[u8], maximum: usize, canonical_numbers: bool) -> Result<Value> {
    require(raw.len() <= maximum, "json_byte_limit")?;
    let mut p = Parser {
        raw,
        at: 0,
        canonical_numbers,
    };
    let value = p.value(0)?;
    p.space();
    require(p.at == raw.len(), "invalid_json")?;
    Ok(value)
}
/// Unique decoded keys and strict JSON syntax, retaining the consuming
/// serde_json number representation and the caller's existing byte bound.
pub fn parse(raw: &[u8], maximum: usize) -> Result<Value> {
    parse_with(raw, maximum, false)
}
/// Legacy canonical mode additionally normalizes finite binary64 values
/// and limits integer digits. Exact big integers require arbitrary_precision.
pub fn canonical_input(raw: &[u8], maximum: usize) -> Result<Value> {
    parse_with(raw, maximum, true)
}
