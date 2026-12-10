use boiled_evidence_core::{
    common::sha, journal, provider_cost, provider_policy, provider_rounds, strict_json,
};
use proptest::prelude::*;
use serde_json::{json, Value};

fn decimal_sum(rows: &[Value], field: &str) -> Value {
    // Independent previous decimal digit accumulation.
    let mut digits = vec![0u8];
    for row in rows {
        let Some(n) = row[field].as_number() else {
            return Value::Null;
        };
        let s = n.to_string();
        if s.contains(['.', 'e', 'E']) || (s.starts_with('-') && s != "-0") {
            return Value::Null;
        }
        let s = if s == "-0" { "0" } else { &s };
        let mut carry = 0;
        for (i, b) in s.bytes().rev().enumerate() {
            if i == digits.len() {
                digits.push(0);
            }
            let total = digits[i] + b - b'0' + carry;
            digits[i] = total % 10;
            carry = total / 10;
        }
        let mut i = s.len();
        while carry != 0 {
            if i == digits.len() {
                digits.push(0);
            }
            let total = digits[i] + carry;
            digits[i] = total % 10;
            carry = total / 10;
            i += 1;
        }
    }
    let s: String = digits
        .into_iter()
        .rev()
        .map(|d| (d + b'0') as char)
        .collect();
    serde_json::from_str(&s).unwrap()
}
fn legacy_raw(rows: &[Value]) -> Value {
    json!({"input_tokens":decimal_sum(rows,"input_tokens"),"output_tokens":decimal_sum(rows,"output_tokens"),
        "input_tokens_details":{"cached_tokens":decimal_sum(rows,"cached_input_tokens"),"cache_write_tokens":decimal_sum(rows,"cache_write_tokens"),
            "cache_write_tokens_details":{"ttl_30m_tokens":decimal_sum(rows,"cache_write_30m_tokens"),"ttl_12h_tokens":decimal_sum(rows,"cache_write_12h_tokens")}},
        "output_tokens_details":{"reasoning_tokens":decimal_sum(rows,"reasoning_tokens")}})
}
fn number() -> impl Strategy<Value = Value> {
    prop_oneof![
        8=>any::<u64>().prop_map(Value::from),
        3=>any::<u128>().prop_map(|n|serde_json::from_str(&n.to_string()).unwrap()),
        1=>any::<i64>().prop_map(Value::from),
        1=>prop::sample::select(vec!["-0","0.0","1e0","-0.0","340282366920938463463374607431768211456","99999999999999999999999999999999999999999999999999999999999999999999"]).prop_map(|s|serde_json::from_str(s).unwrap()),
        1=>Just(Value::Null),1=>Just(json!(true)),1=>Just(json!("42"))
    ]
}
fn complete_row(n: Value) -> Value {
    json!({"input_tokens":n,"output_tokens":n,"cached_input_tokens":n,"cache_write_tokens":n,
        "cache_write_30m_tokens":n,"cache_write_12h_tokens":n,"reasoning_tokens":n,"stream_event_count":n})
}
proptest! {
    #[test]
    fn round_integer_and_cache_projection_match_previous_path(numbers in prop::collection::vec(number(),0..80)){
        let rows:Vec<_>=numbers.into_iter().map(complete_row).collect();
        let raw=legacy_raw(&rows);
        prop_assert_eq!(provider_rounds::raw_usage(&rows).to_string(),raw.to_string());
        let tariff=json!(["1","0.1","1.25","2.5","5"]);
        let elapsed=json!(7);
        let mut usage=provider_cost::summarize(&raw,&tariff,"30m",&elapsed).unwrap();
        let projected:Vec<_>=rows.iter().map(|r|json!({"input_tokens":r["input_tokens"],"cached_tokens":r["cached_input_tokens"],"cache_write_tokens":r["cache_write_tokens"]})).collect();
        usage["model_calls"]=json!(rows.len());
        usage["provider_rounds_observed"]=json!(rows.len());
        usage["cache"]=provider_policy::cache_summary(&projected,"provider_round");
        usage["provider_invoice_verified"]=json!(false);
        let stream=json!({"transport":"sse","rounds":rows.len(),"event_count":decimal_sum(&rows,"stream_event_count"),"summary_scope":"round_counts_only_no_hidden_reasoning"});
        let expected=json!({"usage":usage,"stream":stream});
        prop_assert_eq!(provider_rounds::summarize(&rows,&tariff,"30m",&elapsed).unwrap().to_string(),expected.to_string());
    }
}

fn make_event(seq: u64, previous: &str, body: Value) -> (Value, String, String) {
    let mut value = json!({"seq":seq,"prev_digest":previous,"kind":"fixture"});
    value
        .as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    let canonical = String::from_utf8(strict_json::canonical(&value).unwrap()).unwrap();
    let digest = sha(canonical.as_bytes());
    value["digest"] = json!(digest);
    (value, canonical, digest)
}
proptest! {
    #[test]
    fn owned_journal_fold_preserves_patch_and_observer_rows(
        changes in prop::collection::vec((0u8..20,any::<u64>(),any::<bool>(),any::<bool>()),1..64)
    ){
        let zero="0".repeat(64);let mut previous=zero.clone();
        let mut patch=json!({"tasks":{},"component_overrides":{}});
        let mut events=Vec::new();let mut records=Vec::new();let mut raw=Vec::new();
        for (i,(id,value,snapshot,override_component)) in changes.into_iter().enumerate(){
            let key=format!("task-{id}");
            let task=json!({"value":value,"data":["검증",true,null]});
            let tasks=json!({key.clone():task});
            let body=if i==0||snapshot {
                patch=json!({"tasks":tasks,"component_overrides":{"v":value},"extra":"preserved"});
                json!({"snapshot":patch})
            }else{
                patch["tasks"].as_object_mut().unwrap().insert(key,task);
                let mut delta=json!({"tasks":tasks});
                if override_component{
                    patch["component_overrides"]=json!({"v":value});
                    delta["component_overrides"]=patch["component_overrides"].clone();
                }
                json!({"delta":delta})
            };
            let (event,canonical,digest)=make_event(i as u64+1,&previous,body);
            raw.extend(event.to_string().as_bytes());raw.push(b'\n');
            events.push(event);records.push(journal::Record{canonical,digest:digest.clone()});
            previous=digest;
        }
        let seq=events.len() as u64;
        let expected=json!({"seq":seq,"last_digest":previous,"has_state":true,"snapshot":true,"patch":patch});
        prop_assert_eq!(journal::fold(journal::Batch{seq:0,previous:zero.clone(),has_state:false,records}).unwrap(),expected.clone());
        for observe in [false,true]{
            let mut exp=expected.clone();
            exp["events"]=if observe{json!(events)}else{json!([])};
            prop_assert_eq!(journal::fold_segment_bytes(&raw,0,&zero,false,observe).unwrap(),exp);
        }
    }
}
#[test]
fn malformed_journal_does_not_accept_invalid_snapshot_or_delta() {
    let zero = "0".repeat(64);
    for (body, err) in [
        (
            json!({"snapshot":{"tasks":[],"component_overrides":{}}}),
            "invalid_event_snapshot",
        ),
        (json!({"delta":{"tasks":{}}}), "invalid_event_delta"),
        (
            json!({"snapshot":null,"delta":{"tasks":{}}}),
            "invalid_event_snapshot",
        ),
    ] {
        let (event, canonical, digest) = make_event(1, &zero, body);
        assert_eq!(
            journal::fold(journal::Batch {
                seq: 0,
                previous: zero.clone(),
                has_state: false,
                records: vec![journal::Record { canonical, digest }]
            })
            .unwrap_err(),
            err
        );
        let raw = format!("{event}\n");
        assert_eq!(
            journal::fold_segment_bytes(raw.as_bytes(), 0, &zero, false, false).unwrap_err(),
            err
        );
    }
}

#[test]
fn streamed_journal_file_preserves_bytes_path_and_error_precedence() {
    use boiled_evidence_core::{common::sha, journal, strict_json};
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("segment.jsonl");
    let zero = "0".repeat(64);
    let mut previous = zero.clone();
    let mut raw = Vec::new();
    for seq in 1..=32 {
        let body = if seq == 1 {
            json!({"snapshot":{"tasks":{"a":{"verified":true}},"component_overrides":{}}})
        } else {
            json!({"delta":{"tasks":{format!("task-{seq}"):{"data":"검증".repeat(1024)}}}})
        };
        let mut event = json!({"seq":seq,"prev_digest":previous,"kind":"fixture"});
        event
            .as_object_mut()
            .unwrap()
            .extend(body.as_object().unwrap().clone());
        previous = sha(&strict_json::canonical(&event).unwrap());
        event["digest"] = json!(previous);
        raw.extend(event.to_string().as_bytes());
        raw.push(b'\n');
    }
    for data in [
        raw.clone(),
        raw[..raw.len() - 1].to_vec(),
        b"not-json\n".to_vec(),
        vec![],
    ] {
        std::fs::write(&path, &data).unwrap();
        for observe in [false, true] {
            assert_eq!(
                journal::fold_segment(&path, 0, &zero, false, observe),
                journal::fold_segment_bytes(&data, 0, &zero, false, observe)
            );
        }
    }
    let mut corrupt = raw;
    corrupt[10] ^= 1;
    std::fs::write(&path, &corrupt).unwrap();
    assert_eq!(
        journal::fold_segment(&path, 0, &zero, false, false),
        journal::fold_segment_bytes(&corrupt, 0, &zero, false, false)
    );
    std::fs::write(&path, vec![b'x'; 5_000_001]).unwrap();
    assert_eq!(
        journal::fold_segment(&path, 0, &zero, false, false).unwrap_err(),
        "invalid_event_journal"
    );
    assert_eq!(
        journal::fold_segment(&path, 0, &zero, true, false).unwrap_err(),
        "invalid_journal_prefix"
    );
}
