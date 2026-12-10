//! Differential numeric grammar tests under each consuming crate's features.
use proptest::prelude::*;
use serde_json::{json, Value};
use std::hint::black_box;
use std::time::Instant;
#[path = "compat/legacy.rs"]
mod legacy;

proptest! {
    #[test]
    fn exact_number_and_nested_tokens_match_previous_parser(
        raw in prop_oneof![
            any::<u64>().prop_map(|v|v.to_string()),
            any::<i64>().prop_map(|v|v.to_string()),
            any::<u128>().prop_map(|v|v.to_string()),
            any::<i128>().prop_map(|v|v.to_string()),
            "[0-9eE+\\-.]{1,50}",
            "[0-9]{1,100}"
        ],
        prefix in any::<bool>(),
        budget in 0usize..200,
    ) {
        let doc=if prefix {format!("[0,{raw},1]")} else {raw};
        for canonical in [false,true] {
            let old=if canonical {legacy::canonical_input(doc.as_bytes(),budget)}
                else {legacy::parse(doc.as_bytes(),budget)};
            let new=if canonical {boiled_json_input::canonical_input(doc.as_bytes(),budget)}
                else {boiled_json_input::parse(doc.as_bytes(),budget)};
            prop_assert_eq!(&old,&new);
            // Value equality alone does not establish number serialization.
            if let (Ok(a),Ok(b))=(old,new) {prop_assert_eq!(a.to_string(),b.to_string());}
        }
    }
}
#[test]
fn integer_boundaries_and_failure_precedence() {
    for doc in [
        "0",
        "-0",
        "00",
        "-00",
        "+1",
        "-",
        "1.",
        "1e",
        "1e+0",
        "1e9999",
        "0.0",
        "-0.0",
        "18446744073709551615",
        "18446744073709551616",
        "-9223372036854775808",
        "-9223372036854775809",
        "340282366920938463463374607431768211456",
        "{\"x\":1,\"\\u0078\":9999}",
        "{\"x\":1,\"x\":-Infinity}",
        "[0,1,]",
        "[1 2]",
        "{\"x\":-0,\"z\":0.0}",
    ] {
        for canonical in [false, true] {
            let old = if canonical {
                legacy::canonical_input(doc.as_bytes(), doc.len())
            } else {
                legacy::parse(doc.as_bytes(), doc.len())
            };
            let new = if canonical {
                boiled_json_input::canonical_input(doc.as_bytes(), doc.len())
            } else {
                boiled_json_input::parse(doc.as_bytes(), doc.len())
            };
            assert_eq!(new, old, "{doc}");
            if let (Ok(a), Ok(b)) = (old, new) {
                assert_eq!(a.to_string(), b.to_string(), "{doc}");
            }
        }
    }
}
fn stats(mut v: Vec<f64>) -> Value {
    v.sort_by(f64::total_cmp);
    json!({"p50_ms":v[v.len()/2],"p95_ms":v[(v.len()*95).div_ceil(100)-1],"samples_ms":v})
}
#[test]
#[ignore = "manual integer parser benchmark"]
fn integer_parser_comparison() {
    let inputs = [
        (
            "integers",
            json!((0..100_000u64).collect::<Vec<_>>()).to_string(),
        ),
        (
            "objects",
            json!((0..20_000u64)
                .map(|i| json!({"id":i,"duration":i*3,"kind":"task","ok":true}))
                .collect::<Vec<_>>())
            .to_string(),
        ),
        (
            "mixed",
            json!((0..30_000i64)
                .map(|i| json!([i, -i, i as f64 / 7.0, "문자열"]))
                .collect::<Vec<_>>())
            .to_string(),
        ),
    ];
    let mut cases = Vec::new();
    for (name, raw) in inputs {
        for canonical in [false, true] {
            let old = if canonical {
                legacy::canonical_input(raw.as_bytes(), raw.len())
            } else {
                legacy::parse(raw.as_bytes(), raw.len())
            }
            .unwrap();
            let new = if canonical {
                boiled_json_input::canonical_input(raw.as_bytes(), raw.len())
            } else {
                boiled_json_input::parse(raw.as_bytes(), raw.len())
            }
            .unwrap();
            assert_eq!(old, new);
            assert_eq!(old.to_string(), new.to_string());
            let mut times = [vec![], vec![]];
            for i in 0..13 {
                for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                    let t = Instant::now();
                    let bytes = black_box(raw.as_bytes());
                    let result = match (arm, canonical) {
                        (0, false) => legacy::parse(bytes, bytes.len()),
                        (0, true) => legacy::canonical_input(bytes, bytes.len()),
                        (1, false) => boiled_json_input::parse(bytes, bytes.len()),
                        _ => boiled_json_input::canonical_input(bytes, bytes.len()),
                    }
                    .unwrap();
                    let elapsed = t.elapsed().as_secs_f64() * 1000.0;
                    black_box(result);
                    if i >= 2 {
                        times[arm].push(elapsed);
                    }
                }
            }
            let [before, after] = times;
            cases.push(json!({"case":name,"canonical":canonical,"input_bytes":raw.len(),"before":stats(before),"after":stats(after)}));
        }
    }
    println!(
        "JSON_INTEGER_COMPARISON={}",
        json!({"pairs":11,"warmups":2,"cases":cases})
    );
}
