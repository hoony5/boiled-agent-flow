//! Worker observation only. Raw log contents never appear in the summary.
use crate::common::*;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;
const KEYS: [&str; 5] = [
    "input_tokens",
    "cached_input_tokens",
    "output_tokens",
    "reasoning_output_tokens",
    "cache_write_input_tokens",
];
const SHORT:&str="Exceeded skills context budget. Some skills were not included in the model-visible skills list.";
static LONG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\AExceeded skills context budget\. All skill descriptions were removed and [0-9]+ additional skills were not included in the model-visible skills list\.\z").unwrap()
});
fn notice(v: &Value) -> bool {
    v["type"] == "item.completed"
        && v["item"]["type"] == "error"
        && v["item"]["message"]
            .as_str()
            .is_some_and(|s| s == SHORT || LONG.is_match(s))
}
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| {
        matches!(
            c,
            '\n' | '\r'
                | '\u{000b}'
                | '\u{000c}'
                | '\u{001c}'
                | '\u{001d}'
                | '\u{001e}'
                | '\u{0085}'
                | '\u{2028}'
                | '\u{2029}'
        )
    })
}
#[derive(Default)]
struct Usage {
    turns: u64,
    invalid: bool,
    totals: [u128; 5],
}
impl Usage {
    fn add(&mut self, v: &Value) {
        self.turns += 1;
        let Some(row) = v.as_object() else {
            self.invalid = true;
            return;
        };
        for (i, key) in KEYS.iter().enumerate() {
            let count = match row.get(*key) {
                None => Some(0),
                Some(x) => x
                    .as_u64()
                    .or_else(|| x.as_number().filter(|n| n.to_string() == "-0").map(|_| 0))
                    .filter(|&n| n <= 1_000_000_000_000),
            };
            if let Some(n) = count {
                self.totals[i] += n as u128;
            } else {
                self.invalid = true;
            }
        }
    }
    fn finish(self) -> Value {
        if self.turns == 0 {
            return json!({"observed":false,"basis":"provider_usage_not_reported"});
        }
        if self.invalid || self.totals[1] > self.totals[0] {
            return json!({"observed":false,"basis":"invalid_provider_usage"});
        }
        let mut v = json!({"observed":true,"basis":"codex_turn_completed_events","provider_turns":self.turns,
            "usd":null,"usd_reason":"model_pricing_and_invoice_not_verified"});
        for (k, n) in KEYS.iter().zip(self.totals) {
            v[*k] = json!(n);
        }
        v
    }
}
pub fn diagnose(raw: &[u8]) -> Value {
    let text = String::from_utf8_lossy(raw);
    let (mut errors, mut notices, mut pending, mut rejected) = (0u64, 0u64, 0u64, false);
    let mut usage = Usage::default();
    for line in lines(&text) {
        let item = serde_json::from_str::<Value>(line)
            .ok()
            .filter(Value::is_object);
        if let Some(v) = item.as_ref() {
            if notice(v) {
                pending += 1;
            } else if v["type"] == "turn.completed" {
                notices += pending;
                pending = 0;
                usage.add(&v["usage"]);
            } else if v["type"] == "error"
                || (v["type"] == "item.completed" && v["item"]["type"] == "error")
            {
                errors += 1;
                rejected |= line.to_lowercase().contains("blocked by policy");
            }
        } else {
            let text = line.to_lowercase();
            if text.contains("blocked by policy") && text.contains("error") {
                errors += 1;
                rejected = true;
            }
        }
    }
    json!({"provider_tool_error_count":errors+pending,"provider_skill_notice_count":notices,
        "provider_policy_rejected":rejected,"provider_log_integrity_unknown":false,
        "usage":usage.finish(),"worker_log_sha256_at_exit":sha(raw)})
}
pub fn exit_status(v: &Value) -> Result<Value> {
    let valid = v["workspace_valid"]
        .as_bool()
        .ok_or("worker_exit_facts_invalid")?;
    let errors = v["tool_errors"]
        .as_u64()
        .ok_or("worker_exit_facts_invalid")?;
    let status = if !valid {
        "workspace_invalid_pending_review"
    } else if errors != 0 {
        "tool_error_pending_review"
    } else if v["exit_code"].as_i64() == Some(0) {
        "completed_pending_review"
    } else {
        "exited_nonzero_pending_review"
    };
    Ok(json!(status))
}
