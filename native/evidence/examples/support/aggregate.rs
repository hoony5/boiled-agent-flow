use boiled_evidence_core::{common::sha, strict_json};
use serde_json::{json, Value};

pub fn journal_fixture(n: usize) -> Vec<u8> {
    let mut tasks = serde_json::Map::new();
    for i in 0..n {
        tasks.insert(format!("task-{i:06}"),json!({"status":"verified","detail":"snapshot evidence and 검증 ".repeat(3),"metrics":{"duration":i,"count":42},"tags":["rust","source","pinned"]}));
    }
    let mut previous = "0".repeat(64);
    let mut raw = Vec::new();
    for seq in 1..=9 {
        let mut event = json!({"seq":seq,"prev_digest":previous,"kind":"fixture"});
        if seq == 1 {
            event["snapshot"] = json!({"tasks":Value::Object(std::mem::take(&mut tasks)),"component_overrides":{"root":{"mode":"local"}}});
        } else {
            let changed: serde_json::Map<_, _> = (0..n.min(128))
                .map(|i| {
                    (
                        format!("task-{i:06}"),
                        json!({"status":"verified","revision":seq,"detail":"delta evidence"}),
                    )
                })
                .collect();
            event["delta"] =
                json!({"tasks":changed,"component_overrides":{"root":{"revision":seq}}});
        }
        previous = sha(&strict_json::canonical(&event).unwrap());
        event["digest"] = json!(previous);
        raw.extend(event.to_string().as_bytes());
        raw.push(b'\n');
    }
    assert!(raw.len() <= 5_000_000);
    raw
}
pub fn provider_rows(n: usize) -> Vec<Value> {
    (0..n).map(|i|json!({"input_tokens":1000+i%97,"output_tokens":25+i%7,
        "cached_input_tokens":if i%4==0{0}else{400},"cache_write_tokens":100,
        "cache_write_30m_tokens":100,"cache_write_12h_tokens":0,"reasoning_tokens":7,"stream_event_count":16})).collect()
}

pub fn journal_balanced_fixture(events: usize, per_event: usize) -> Vec<u8> {
    let mut previous = "0".repeat(64);
    let mut raw = Vec::new();
    for i in 0..events {
        let tasks:serde_json::Map<_,_>=(0..per_event).map(|j|(
            format!("task-{:06}",i*per_event+j),
            json!({"status":"verified","detail":"transaction snapshot evidence 검증 ".repeat(3),"metrics":{"duration":j,"count":42}})
        )).collect();
        let mut event = json!({"seq":i+1,"prev_digest":previous,"kind":"fixture"});
        if i == 0 {
            event["snapshot"] = json!({"tasks":tasks,"component_overrides":{}});
        } else {
            event["delta"] = json!({"tasks":tasks});
        }
        previous = sha(&strict_json::canonical(&event).unwrap());
        event["digest"] = json!(previous);
        raw.extend(event.to_string().as_bytes());
        raw.push(b'\n');
    }
    assert!(raw.len() <= 5_000_000);
    raw
}
