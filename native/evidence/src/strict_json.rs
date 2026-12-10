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
fn bytes(out: &mut impl std::io::Write, value: &[u8]) -> Result<()> {
    out.write_all(value)
        .map_err(|_| "invalid_json_write".into())
}
fn string(out: &mut impl std::io::Write, value: &str) -> Result<()> {
    serde_json::to_writer(out, value).map_err(|_| "invalid_json_string".into())
}
fn write(value: &Value, out: &mut impl std::io::Write, depth: usize) -> Result<()> {
    require(depth <= MAX_DEPTH, "json_nesting_limit")?;
    match value {
        Value::Null => bytes(out, b"null")?,
        Value::Bool(v) => bytes(out, if *v { b"true" } else { b"false" })?,
        Value::String(s) => string(out, s)?,
        Value::Number(n) => {
            if n.as_i64().is_some() || n.as_u64().is_some() {
                // Display writes the retained decimal integer spelling,
                // including -0, without an intermediate String.
                write!(out, "{n}").map_err(|_| "invalid_json_number")?;
            } else {
                let raw = n.to_string();
                if raw.contains(['.', 'e', 'E']) {
                    bytes(
                        out,
                        float(n.as_f64().ok_or("nonfinite_json_number")?)?.as_bytes(),
                    )?;
                } else {
                    bytes(out, raw.as_bytes())?;
                }
            }
        }
        Value::Array(xs) => {
            bytes(out, &[b'['])?;
            for (i, x) in xs.iter().enumerate() {
                if i != 0 {
                    bytes(out, &[b','])?;
                }
                write(x, out, depth + 1)?;
            }
            bytes(out, &[b']'])?;
        }
        Value::Object(xs) => {
            bytes(out, &[b'{'])?;
            // Avoid allocating and looking up keys again when the map is
            // already ordered. Feature-unified insertion-order maps still
            // use the explicit lexical ordering contract.
            let mut pair = |(i, (key, value)): (usize, (&String, &Value))| -> Result<()> {
                if i != 0 {
                    bytes(out, &[b','])?;
                }
                string(out, key)?;
                bytes(out, &[b':'])?;
                write(value, out, depth + 1)
            };
            if xs.keys().is_sorted() {
                xs.iter().enumerate().try_for_each(&mut pair)?;
            } else {
                let mut entries: Vec<_> = xs.iter().collect();
                entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
                entries.into_iter().enumerate().try_for_each(&mut pair)?;
            }
            bytes(out, &[b'}'])?;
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

/// SHA-256 of the exact canonical bytes, without retaining the serialized
/// document. The writer still checks every value before the final byte limit.
pub fn canonical_sha256(value: &Value) -> Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::{self, BufWriter, Write};
    struct Sink {
        hash: Sha256,
        len: usize,
    }
    impl Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.len = self.len.saturating_add(bytes.len());
            self.hash.update(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    // Coalesce small serializer writes before updating the digest.
    let mut out = BufWriter::with_capacity(
        8192,
        Sink {
            hash: Sha256::new(),
            len: 0,
        },
    );
    write(value, &mut out, 0)?;
    out.flush().map_err(|_| "invalid_json_write")?;
    let sink = out.into_inner().map_err(|_| "invalid_json_write")?;
    require(sink.len <= MAX_BYTES, "json_byte_limit")?;
    Ok(format!("{:x}", sink.hash.finalize()))
}
pub fn canonical_bytes(raw: &[u8]) -> Result<Vec<u8>> {
    canonical(&parse(raw)?)
}

#[cfg(test)]
mod canonical_writer_tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    // Previous canonical byte writer, kept as a differential oracle.
    fn legacy(v: &Value, out: &mut Vec<u8>, depth: usize) -> Result<()> {
        require(depth <= MAX_DEPTH, "json_nesting_limit")?;
        match v {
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
                    legacy(x, out, depth + 1)?;
                }
                out.push(b']');
            }
            Value::Object(xs) => {
                out.push(b'{');
                let mut keys: Vec<_> = xs.keys().collect();
                keys.sort_unstable();
                for (i, key) in keys.into_iter().enumerate() {
                    if i != 0 {
                        out.push(b',');
                    }
                    string(out, key)?;
                    out.push(b':');
                    legacy(&xs[key], out, depth + 1)?;
                }
                out.push(b'}');
            }
        }
        Ok(())
    }
    fn old(v: &Value) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        legacy(v, &mut out, 0)?;
        require(out.len() <= MAX_BYTES, "json_byte_limit")?;
        Ok(out)
    }
    fn arbitrary_value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            any::<u64>().prop_map(Value::from),
            any::<u128>().prop_map(|n| serde_json::from_str::<Value>(&n.to_string()).unwrap()),
            any::<i128>().prop_map(|n| serde_json::from_str::<Value>(&n.to_string()).unwrap()),
            any::<f64>()
                .prop_filter("finite", |v| v.is_finite())
                .prop_map(Value::from),
            ".{0,24}".prop_map(Value::from),
        ];
        leaf.prop_recursive(5, 128, 6, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..8).prop_map(Value::Array),
                prop::collection::btree_map(".{0,12}", inner, 0..8)
                    .prop_map(|map| Value::Object(map.into_iter().collect()))
            ]
        })
    }
    proptest! {
        #[test]
        fn sorted_writer_preserves_previous_canonical_bytes(v in arbitrary_value()) {
            let expected=old(&v);
            prop_assert_eq!(canonical(&v),expected.clone());
            prop_assert_eq!(canonical_sha256(&v),expected.map(|bytes|sha(&bytes)));
        }
    }
    #[test]
    fn decimal_lexemes_and_limits_are_preserved() {
        for raw in [
            "-0",
            "0",
            "-0.0",
            "1e0",
            "1e-07",
            "9007199254740993",
            "18446744073709551616",
            "-9223372036854775809",
            "1e999",
            "1.234567890123456789",
            "{\"z\":1,\"a\":-0,\"x\":{\"q\":1.0,\"b\":1e-07}}",
        ] {
            let value = parse_preserving(raw.as_bytes(), MAX_BYTES).unwrap();
            assert_eq!(canonical(&value), old(&value), "{raw}");
            assert_eq!(
                canonical_sha256(&value),
                old(&value).map(|b| sha(&b)),
                "{raw}"
            );
        }
        let mut depth = Value::Null;
        for _ in 0..=MAX_DEPTH {
            depth = Value::Array(vec![depth]);
        }
        assert_eq!(canonical(&depth), old(&depth));
        assert_eq!(canonical_sha256(&depth), old(&depth).map(|b| sha(&b)));
        let value = Value::String("a".repeat(MAX_BYTES));
        assert_eq!(canonical(&value), old(&value));
        assert_eq!(canonical_sha256(&value), old(&value).map(|b| sha(&b)));
    }

    #[test]
    #[ignore = "manual canonical digest benchmark"]
    fn canonical_digest_comparison() {
        use std::{hint::black_box, time::Instant};
        let fixtures=[
            ("small",json!({"seq":1,"snapshot":{"tasks":{"a":{"verified":true}},"component_overrides":{}}})),
            ("integers",json!((0..100000u64).collect::<Vec<_>>())),
            ("objects",json!((0..20000u64).map(|i|json!({"id":i,"name":"검증","verified":true,"duration_ms":i*3,"metrics":{"count":i,"score":42}})).collect::<Vec<_>>())),
        ];
        let mut cases = Vec::new();
        for (name, v) in fixtures {
            let bytes = canonical(&v).unwrap();
            let expected = sha(&bytes);
            let repeats = if name == "small" { 1000 } else { 1 };
            let mut times = [vec![], vec![]];
            for i in 0..23 {
                for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                    let t = Instant::now();
                    for _ in 0..repeats {
                        let digest = if arm == 0 {
                            sha(&canonical(black_box(&v)).unwrap())
                        } else {
                            canonical_sha256(black_box(&v)).unwrap()
                        };
                        assert_eq!(digest, expected);
                    }
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    if i >= 2 {
                        times[arm].push(ms);
                    }
                }
            }
            let stats = |mut v: Vec<f64>| {
                v.sort_by(f64::total_cmp);
                json!({"p50_ms":v[v.len()/2],"p95_ms":v[(v.len()*95).div_ceil(100)-1],"samples_ms":v})
            };
            let [before, after] = times;
            cases.push(json!({"case":name,"bytes":bytes.len(),"hashes_per_sample":repeats,"before":stats(before),"after":stats(after)}));
        }
        println!(
            "CANONICAL_DIGEST={}",
            json!({"pairs":21,"warmups":2,"cases":cases})
        );
    }

    #[test]
    #[ignore = "manual paired canonical writer benchmark"]
    fn canonical_writer_comparison() {
        use std::{hint::black_box, time::Instant};
        fn stats(mut xs: Vec<f64>) -> Value {
            xs.sort_by(f64::total_cmp);
            json!({"p50_ms":xs[xs.len()/2],"p95_ms":xs[(xs.len()*95).div_ceil(100)-1],"samples_ms":xs})
        }
        let fixtures=[
            ("integers",json!((0..100000u64).collect::<Vec<_>>())),
            ("objects",json!((0..20000u64).map(|i|json!({"id":i,"name":"검증","verified":true,"duration_ms":i*3,"metrics":{"count":i,"score":42}})).collect::<Vec<_>>())),
            ("mixed",json!((0..10000u64).map(|i|json!({"id":i,"value":i as f64/7.0,"negative":-(i as i64),"name":"café 😀"})).collect::<Vec<_>>())),
        ];
        let mut cases = Vec::new();
        for (name, v) in fixtures {
            let expected = old(&v).unwrap();
            assert_eq!(canonical(&v).unwrap(), expected);
            let mut times = [vec![], vec![]];
            for i in 0..23 {
                for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                    let t = Instant::now();
                    let got = if arm == 0 {
                        old(black_box(&v))
                    } else {
                        canonical(black_box(&v))
                    }
                    .unwrap();
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    assert_eq!(got, expected);
                    if i >= 2 {
                        times[arm].push(ms);
                    }
                }
            }
            let [before, after] = times;
            cases.push(json!({"case":name,"bytes":expected.len(),"before":stats(before),"after":stats(after)}));
        }
        println!(
            "CANONICAL_WRITER={}",
            json!({"pairs":21,"warmups":2,"cases":cases})
        );
    }
}
