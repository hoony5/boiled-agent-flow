//! Incremental SSE framing and operational metadata, with caller-owned I/O.
//! The reader supplies a borrowed line valid until the next read. Only the
//! current frame, sequence identities and final response are retained.
use crate::common::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const MAX_FRAME_BYTES: usize = 10_000_000;

pub trait LineSource {
    fn line(&mut self) -> Result<Option<&[u8]>>;
}

pub struct Lines<'a>(std::slice::SplitInclusive<'a, u8, fn(&u8) -> bool>);
fn newline(b: &u8) -> bool {
    *b == b'\n'
}
impl<'a> Lines<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self(bytes.split_inclusive(newline as fn(&u8) -> bool))
    }
}
impl LineSource for Lines<'_> {
    fn line(&mut self) -> Result<Option<&[u8]>> {
        Ok(self.0.next())
    }
}

#[derive(Default)]
pub struct Frames {
    data: Vec<u8>,
    buffered: bool,
    ended: bool,
}
impl Frames {
    pub fn next(&mut self, source: &mut impl LineSource) -> Result<Option<Value>> {
        let event = self.next_with(source, |raw| {
            crate::strict_json::parse(raw).map_err(|_| "responses_sse_invalid_json".into())
        })?;
        if let Some(value) = &event {
            require(
                value.is_object() && value["type"].is_string(),
                "responses_sse_invalid_event",
            )?;
        }
        Ok(event)
    }
    fn next_with<T>(
        &mut self,
        source: &mut impl LineSource,
        parse: impl FnOnce(&[u8]) -> Result<T>,
    ) -> Result<Option<T>> {
        if self.ended {
            return Ok(None);
        }
        while let Some(line) = source.line()? {
            let line = trim_ending(line);
            if line.is_empty() {
                if self.buffered {
                    return self.finish_frame(parse);
                }
            } else if let Some(part) = line.strip_prefix(b"data:") {
                let part = part.strip_prefix(b" ").unwrap_or(part);
                let added = part.len().saturating_add(usize::from(self.buffered));
                require(
                    added <= MAX_FRAME_BYTES.saturating_sub(self.data.len()),
                    "responses_sse_frame_limit",
                )?;
                if self.buffered {
                    self.data.push(b'\n');
                }
                self.data.extend_from_slice(part);
                self.buffered = true;
            } else {
                require(
                    [b":".as_slice(), b"event:", b"id:", b"retry:"]
                        .iter()
                        .any(|p| line.starts_with(p)),
                    "responses_sse_invalid_line",
                )?;
            }
        }
        require(!self.buffered, "responses_sse_truncated_frame")?;
        self.ended = true;
        Ok(None)
    }

    fn finish_frame<T>(&mut self, parse: impl FnOnce(&[u8]) -> Result<T>) -> Result<Option<T>> {
        self.buffered = false;
        if self.data == b"[DONE]" {
            self.ended = true;
            self.data.clear();
            return Ok(None);
        }
        let value = parse(&self.data)?;
        self.data.clear();
        Ok(Some(value))
    }
}
fn trim_ending(mut line: &[u8]) -> &[u8] {
    while line.last().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
        line = &line[..line.len() - 1];
    }
    line
}
#[derive(Hash, PartialEq, Eq)]
enum Sequence {
    Integer(i128),
    Wide(String),
}

fn sequence(value: &Value) -> Option<Sequence> {
    let n = value.as_number()?;
    if let Some(i) = n.as_i64() {
        return Some(Sequence::Integer(i as i128));
    }
    if let Some(i) = n.as_u64() {
        return Some(Sequence::Integer(i as i128));
    }
    let s = n.to_string();
    if s.contains(['.', 'e', 'E']) {
        return None;
    }
    // In arbitrary-precision mode a numeric token may be wider than u64.
    // Preserve its exact canonical identity, including negative zero.
    Some(if s == "-0" {
        Sequence::Integer(0)
    } else {
        Sequence::Wide(s)
    })
}

// A word represents 64 neighboring integer identities; sparse and
// negative numbers retain exact identity, as do arbitrary-width strings.
#[derive(Default)]
struct SequenceSet {
    words: HashMap<i128, u64>,
    wide: HashSet<String>,
}
impl SequenceSet {
    fn insert(&mut self, sequence: Sequence) -> bool {
        match sequence {
            Sequence::Integer(n) => {
                let word = self.words.entry(n.div_euclid(64)).or_default();
                let mask = 1u64 << n.rem_euclid(64);
                let fresh = *word & mask == 0;
                *word |= mask;
                fresh
            }
            Sequence::Wide(s) => self.wide.insert(s),
        }
    }
}

fn millis(seconds: f64) -> Result<u64> {
    let ms = seconds * 1000.0;
    require(
        ms.is_finite() && ms < u64::MAX as f64,
        "responses_sse_invalid_clock",
    )?;
    Ok(ms.max(0.0) as u64)
}
fn output_event(kind: &str) -> bool {
    matches!(
        kind,
        "response.output_item.added"
            | "response.output_item.done"
            | "response.function_call_arguments.delta"
            | "response.output_text.delta"
    )
}
fn failure(kind: &str, code: Option<&str>, response: &Value) -> Option<&'static str> {
    match kind {
        "error" => Some(error_category(code, "error")),
        "response.failed" => Some(error_category(response["error"]["code"].as_str(), "failed")),
        "response.incomplete" => Some(match response["incomplete_details"]["reason"].as_str() {
            Some("max_output_tokens") => "incomplete_max_output_tokens",
            Some("content_filter") => "incomplete_content_filter",
            _ => "incomplete_other",
        }),
        _ => None,
    }
}

// Only fixed categories leave the native boundary. Unknown provider fields,
// error messages, parameter values and response bodies are never echoed.
fn error_category(code: Option<&str>, fallback: &'static str) -> &'static str {
    match code {
        Some("rate_limit_exceeded") => "rate_limit",
        Some("insufficient_quota" | "billing_hard_limit_reached") => "quota",
        Some("server_error" | "internal_server_error" | "overloaded") => "provider_server",
        Some("invalid_api_key" | "invalid_authentication" | "permission_denied") => "authorization",
        Some("model_not_found" | "model_not_supported") => "model_unavailable",
        Some(
            "invalid_request_error"
            | "invalid_request"
            | "unsupported_parameter"
            | "unsupported_value",
        ) => "invalid_request",
        _ => fallback,
    }
}
#[derive(Default)]
struct Summary {
    seen: SequenceSet,
    by_type: BTreeMap<String, u64>,
    count: u64,
    duplicates: u64,
    delta_count: u64,
    delta_bytes: u64,
    first_event: Option<u64>,
    first_output: Option<u64>,
    completed: Option<Value>,
}
impl Summary {
    fn ingest(
        &mut self,
        kind: &str,
        sequence_value: &Value,
        delta: Option<&str>,
        response: Value,
        code: Option<&str>,
        elapsed: f64,
    ) -> Result<()> {
        // A terminal failure is never hidden by sequence deduplication.
        if let Some(reason) = failure(kind, code, &response) {
            return Err(format!("responses_sse_terminal_failure:{reason}"));
        }
        if sequence(sequence_value).is_some_and(|n| !self.seen.insert(n)) {
            require(
                kind != "response.completed",
                "responses_sse_duplicate_completion_sequence",
            )?;
            self.duplicates += 1;
            return Ok(());
        }
        self.count += 1;
        if let Some(count) = self.by_type.get_mut(kind) {
            *count += 1;
        } else {
            self.by_type.insert(kind.to_owned(), 1);
        }
        let elapsed = millis(elapsed)?;
        self.first_event.get_or_insert(elapsed);
        if output_event(kind) {
            self.first_output.get_or_insert(elapsed);
        }
        if kind.ends_with(".delta") {
            self.delta_count += 1;
            self.delta_bytes += delta.map_or(0, |s| s.len() as u64);
        }
        if kind == "response.completed" {
            require(
                self.completed.is_none(),
                "responses_sse_multiple_completions",
            )?;
            self.completed = Some(response).filter(|v| v.is_object() && v["status"] == "completed");
            require(self.completed.is_some(), "responses_sse_invalid_completion")?;
        }
        Ok(())
    }
    fn finish(self, elapsed: f64) -> Result<Value> {
        let response = self
            .completed
            .filter(|r| r.is_object() && r["status"] == "completed")
            .ok_or("responses_sse_missing_completed")?;
        let summary = json!({"transport":"sse","event_count":self.count,
            "delta_count":self.delta_count,"delta_utf8_bytes":self.delta_bytes,
            "first_event_ms":self.first_event,"first_output_ms":self.first_output,
            "elapsed_ms":millis(elapsed)?,"duplicate_sequence_count":self.duplicates,
            "event_types":self.by_type,"summary_scope":"operational_metadata_only_no_hidden_reasoning"});
        Ok(Value::Object(
            [
                ("response".to_owned(), response),
                ("summary".to_owned(), summary),
            ]
            .into_iter()
            .collect(),
        ))
    }
}
const SUMMARY_FIELDS: [&str; 5] = ["type", "sequence_number", "delta", "response", "code"];
pub fn consume(
    source: &mut impl LineSource,
    mut elapsed: impl FnMut() -> Result<f64>,
) -> Result<Value> {
    let mut frames = Frames::default();
    let mut summary = Summary::default();
    while frames
        .next_with(source, |raw| {
            let fields = boiled_json_input::canonical_fields(raw, MAX_FRAME_BYTES, &SUMMARY_FIELDS)
                .map_err(|_| "responses_sse_invalid_json")?
                .ok_or("responses_sse_invalid_event")?;
            let [kind, number, delta, response, code] = fields;
            let kind = kind.as_str().ok_or("responses_sse_invalid_event")?;
            summary.ingest(
                kind,
                number.as_value(),
                delta.as_str(),
                response.into_value(),
                code.as_str(),
                elapsed()?,
            )
        })?
        .is_some()
    {}
    summary.finish(elapsed()?)
}
pub fn replay(raw: &[u8], times: &[f64]) -> Result<Value> {
    let mut times = times.iter().copied();
    let result = consume(&mut Lines::new(raw), || {
        times.next().ok_or("responses_sse_missing_clock".into())
    })?;
    require(times.next().is_none(), "responses_sse_extra_clock")?;
    Ok(result)
}

type ReadFn = unsafe extern "C" fn(*mut usize) -> *const u8;
type ClockFn = unsafe extern "C" fn() -> f64;
struct CallbackSource(ReadFn);
impl LineSource for CallbackSource {
    fn line(&mut self) -> Result<Option<&[u8]>> {
        let mut len = 0;
        let ptr = unsafe { (self.0)(&mut len) };
        if ptr.is_null() {
            return if len == 0 {
                Ok(None)
            } else {
                Err("responses_sse_host_read_error".into())
            };
        }
        require(len <= isize::MAX as usize, "responses_sse_invalid_buffer")?;
        // The calling ABI contract requires the host to retain the memory
        // until the next read callback or the return of the native call.
        Ok(Some(unsafe { std::slice::from_raw_parts(ptr, len) }))
    }
}
fn reply(result: std::thread::Result<Result<Value>>) -> *mut std::ffi::c_char {
    let value = match result {
        Ok(Ok(v)) => json!({"ok":true,"result":v}),
        Ok(Err(e)) => json!({"ok":false,"error":e}),
        Err(_) => json!({"ok":false,"error":"internal_native_error"}),
    };
    std::ffi::CString::new(value.to_string())
        .expect("JSON has no literal NUL")
        .into_raw()
}
/// # Safety
/// Callbacks are synchronous, on the calling thread. Read must return a
/// readable byte span retained until its next invocation or function return.
/// Null with length zero means EOF; null with nonzero length means failure.
/// Clock supplies elapsed seconds. Release returned JSON with evidence_free.
#[no_mangle]
pub unsafe extern "C" fn evidence_sse_consume(
    read: Option<ReadFn>,
    clock: Option<ClockFn>,
) -> *mut std::ffi::c_char {
    reply(std::panic::catch_unwind(|| {
        let mut source = CallbackSource(read.ok_or("responses_sse_reader_required")?);
        let clock = clock.ok_or("responses_sse_clock_required")?;
        consume(&mut source, || {
            let value = unsafe { clock() };
            require(value.is_finite(), "responses_sse_invalid_clock")?;
            Ok(value)
        })
    }))
}
/// # Safety
/// Same borrowed-line callback contract as evidence_sse_consume. Returns the
/// next event or null at EOF/[DONE]. Free returned JSON with evidence_free.
#[no_mangle]
pub unsafe extern "C" fn evidence_sse_next(read: Option<ReadFn>) -> *mut std::ffi::c_char {
    reply(std::panic::catch_unwind(|| {
        let mut source = CallbackSource(read.ok_or("responses_sse_reader_required")?);
        Ok(Frames::default().next(&mut source)?.unwrap_or(Value::Null))
    }))
}

#[cfg(test)]
mod sequence_tests {
    use super::*;
    use proptest::prelude::*;
    fn legacy(value: &Value) -> Option<String> {
        let s = value.as_number()?.to_string();
        if s.contains(['.', 'e', 'E']) {
            None
        } else {
            Some(if s == "-0" { "0".into() } else { s })
        }
    }
    proptest! {
        #[test]
        fn sequence_identity_matches_legacy(
            raw in prop_oneof![
                any::<i128>().prop_map(|v|v.to_string()),
                any::<u128>().prop_map(|v|v.to_string()),
                any::<i64>().prop_map(|v|format!("{v}.0")),
                Just("-0".to_string()),Just("-0.0".to_string()),Just("1e0".to_string())
            ],
        ){
            let v=crate::strict_json::parse(raw.as_bytes()).unwrap();
            let new=sequence(&v).map(|s|match s {Sequence::Integer(n)=>n.to_string(),Sequence::Wide(s)=>s});
            prop_assert_eq!(new,legacy(&v));
        }
    }

    proptest! {
        #[test]
        fn grouped_sequence_words_match_exact_set(
            values in prop::collection::vec(prop_oneof![
                (-200i64..200).prop_map(|v| v.to_string()),
                any::<i64>().prop_map(|v|v.to_string()),
                any::<u64>().prop_map(|v|v.to_string()),
                any::<i128>().prop_map(|v|v.to_string()),
                any::<u128>().prop_map(|v|v.to_string()),
                Just("-0".to_string()),Just("1.0".to_string())
            ],0..500)
        ) {
            let mut expected=HashSet::new();
            let mut actual=SequenceSet::default();
            for raw in values {
                let value=crate::strict_json::parse(raw.as_bytes()).unwrap();
                for _ in 0..2 {
                    let old=legacy(&value).map(|n|expected.insert(n));
                    let new=sequence(&value).map(|n|actual.insert(n));
                    prop_assert_eq!(old,new);
                }
            }
        }
    }
    #[test]
    fn dense_sequences_use_one_word_per_64_integer_identities() {
        let mut set = SequenceSet::default();
        for i in -65536..65536 {
            assert!(set.insert(Sequence::Integer(i)));
            assert!(!set.insert(Sequence::Integer(i)));
        }
        assert_eq!(set.words.len(), 2048);
        assert!(set.wide.is_empty());
        for n in [i128::MIN, i128::MAX, u64::MAX as i128] {
            assert!(set.insert(Sequence::Integer(n)));
            assert!(!set.insert(Sequence::Integer(n)));
        }
    }
}

#[cfg(test)]
mod projected_tests {
    use super::*;
    use proptest::prelude::*;
    fn old_project(raw: &[u8], maximum: usize) -> Result<Value> {
        let mut v = boiled_json_input::canonical_input(raw, maximum)?;
        if let Some(o) = v.as_object_mut() {
            o.retain(|k, _| {
                ["type", "sequence_number", "delta", "response", "code"].contains(&k.as_str())
            });
        }
        Ok(v)
    }
    proptest! {
        #[test]
        fn projection_preserves_full_validation_and_retained_values(
            raw in prop_oneof![
                ".{0,512}",
                prop::collection::vec(prop_oneof![
                    Just(r#""type":"response.output_text.delta""#.to_owned()),
                    Just(r#""ty\u0070e":"duplicate""#.to_owned()),
                    Just(r#""delta":"hello \uD83D\uDE00""#.to_owned()),
                    Just(r#""response":{"x":[1,2,3]}"#.to_owned()),
                    Just(r#""ignored":{"nested":{"k":1,"\u006b":2}}"#.to_owned()),
                    Just(r#""ignored":[1e9999]"#.to_owned()),
                    any::<i128>().prop_map(|n|format!(r#""sequence_number":{n}"#)),
                    ".{0,128}",
                ],0..12).prop_map(|parts|format!("{{{}}}",parts.join(",")))
            ],
            small in any::<bool>()
        ){
            let maximum=if small{raw.len().saturating_sub(1)}else{raw.len()};
            let expected=old_project(raw.as_bytes(),maximum);
            let actual=boiled_json_input::canonical_projected(raw.as_bytes(),maximum,&["type","sequence_number","delta","response","code"]);
            prop_assert_eq!(&actual,&expected);
            let fields=boiled_json_input::canonical_fields(raw.as_bytes(),maximum,&SUMMARY_FIELDS);
            let actual=fields.map(|fields|fields.map(|fields|{
                Value::Object(SUMMARY_FIELDS.into_iter().zip(fields).filter_map(|(key,v)|{
                    if matches!(v,boiled_json_input::Field::Missing){None}else{Some((key.to_owned(),v.into_value()))}
                }).collect())
            }));
            let expected=expected.map(|v|v.is_object().then_some(v));
            prop_assert_eq!(actual,expected);
        }
    }
    fn previous_replay(raw: &[u8], times: &[f64]) -> Result<Value> {
        let mut source = Lines::new(raw);
        let mut frames = Frames::default();
        let mut summary = Summary::default();
        let mut times = times.iter().copied();
        let mut elapsed = || times.next().ok_or("responses_sse_missing_clock".to_owned());
        while let Some(mut event) = frames.next_with(&mut source, |raw| {
            old_project(raw, MAX_FRAME_BYTES).map_err(|_| "responses_sse_invalid_json".into())
        })? {
            require(
                event.is_object() && event["type"].is_string(),
                "responses_sse_invalid_event",
            )?;
            let response = event
                .as_object_mut()
                .unwrap()
                .remove("response")
                .unwrap_or(Value::Null);
            summary.ingest(
                event["type"].as_str().unwrap(),
                &event["sequence_number"],
                event["delta"].as_str(),
                response,
                event["code"].as_str(),
                elapsed()?,
            )?;
        }
        let result = summary.finish(elapsed()?)?;
        require(times.next().is_none(), "responses_sse_extra_clock")?;
        Ok(result)
    }

    proptest! {
        #[test]
        fn fixed_projection_replay_preserves_validation_and_clock(
            events in prop::collection::vec(prop_oneof![
                (any::<u64>(),".{0,24}").prop_map(|(n,delta)|json!({"type":"response.output_text.delta","sequence_number":n,"delta":delta}).to_string()),
                Just(r#"{"type":"response.completed","response":{"status":"completed","output":[1,2]}}"#.to_owned()),
                Just(r#"{"type":"response.failed","response":{"error":{"code":"server_error"}}}"#.to_owned()),
                Just(r#"{"type":"error","code":"rate_limit_exceeded","sequence_number":0}"#.to_owned()),
                Just(r#"{"type":"response.incomplete","response":{"incomplete_details":{"reason":"content_filter"}}}"#.to_owned()),
                Just(r#"{"type":"response.output_text.delta","sequence_number":0,"delta":"x","ignored":{"a":1,"\u0061":2}}"#.to_owned()),
                Just(r#"{"type":"x","sequence_number":1.0,"delta":null}"#.to_owned()),
                Just(r#"{"type":false}"#.to_owned()),
                Just(r#"{"type":"x","ty\u0070e":"duplicate"}"#.to_owned()),
                Just(r#"{"type":"x","a":1,"b":2,"c":3,"d":4,"e":5,"f":6,"g":7,"h":8,"i":9,"\u0061":0}"#.to_owned()),
                Just(r#"{"type":"response.output_text.delta","sequence_number":340282366920938463463374607431768211456,"delta":"\uD83D\uDE00"}"#.to_owned()),
                Just("null".to_owned()),Just("[DONE]".to_owned()),".{0,64}"
            ],0..24),
            clock_count in 0usize..30,
            invalid_clock in any::<bool>()
        ){
            let raw=events.iter().map(|e|format!("data: {e}\n\n")).collect::<String>();
            let times:Vec<_>=(0..clock_count).map(|i|if invalid_clock&&i==2{f64::NAN}else{i as f64/100.0}).collect();
            prop_assert_eq!(replay(raw.as_bytes(),&times),previous_replay(raw.as_bytes(),&times));
        }
    }

    #[test]
    fn ignored_depth_and_duplicate_keys_still_fail() {
        for raw in [
            r#"{"type":"ok","ignored":{"a":1,"\u0061":2}}"#.to_owned(),
            r#"{"type":"ok","ignored":[NaN]}"#.to_owned(),
            r#"{"type":"ok","ignored":[-Infinity]}"#.to_owned(),
            r#"{"type":"ok","ignored":[1e9999]}"#.to_owned(),
            format!("{{\"ignored\":{}0{}}}", "[".repeat(129), "]".repeat(129)),
            format!("{{\"ignored\":{}}}", "1".repeat(4301)),
        ] {
            let expected = old_project(raw.as_bytes(), raw.len());
            assert!(expected.is_err());
            assert_eq!(
                boiled_json_input::canonical_projected(raw.as_bytes(), raw.len(), &["type"]),
                expected
            );
        }
    }
}
