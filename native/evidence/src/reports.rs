use crate::{common::*, qa};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::PathBuf};
use xml::attribute::OwnedAttribute;
use xml::reader::{ParserConfig2, XmlEvent};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Pass,
    Fail,
    Skip,
}
struct Case {
    id: String,
    status: Status,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Junit,
    Trx,
}
fn format(fmt: &str) -> Result<Format> {
    match fmt {
        "junit" => Ok(Format::Junit),
        "trx" => Ok(Format::Trx),
        _ => Err("unsupported_test_report_format".into()),
    }
}
fn guard(raw: &[u8]) -> Result<()> {
    require(
        (1..=2_000_000).contains(&raw.len()),
        "invalid_test_report_size",
    )?;
    // Match the legacy case-insensitive, NUL-stripped byte stream.
    // Ordinary UTF-8 reports do not need a normalized copy.
    static FORBIDDEN: std::sync::LazyLock<aho_corasick::AhoCorasick> =
        std::sync::LazyLock::new(|| {
            aho_corasick::AhoCorasickBuilder::new()
                .ascii_case_insensitive(true)
                .build(["<!DOCTYPE", "<!ENTITY"])
                .unwrap()
        });
    if !raw.contains(&0) {
        return require(!FORBIDDEN.is_match(raw), "xml_external_entities_forbidden");
    }
    // For NUL-interleaved input keep the original normalization and
    // match contract. The measured state-machine variant was slower.
    let normalized: Vec<_> = raw
        .iter()
        .filter(|x| **x != 0)
        .map(u8::to_ascii_uppercase)
        .collect();
    require(
        !normalized.windows(9).any(|w| w == b"<!DOCTYPE")
            && !normalized.windows(8).any(|w| w == b"<!ENTITY"),
        "xml_external_entities_forbidden",
    )
}
fn attr<'a>(attrs: &'a [OwnedAttribute], name: &str) -> &'a str {
    attrs
        .iter()
        .find(|a| a.name.local_name == name && a.name.namespace.is_none())
        .map(|a| a.value.as_str())
        .unwrap_or("")
}
fn junit_case(attrs: &[OwnedAttribute]) -> Case {
    let title = attr(attrs, "name");
    let prefix = attr(attrs, "classname");
    Case {
        id: if prefix.is_empty() {
            title.into()
        } else {
            format!("{prefix}::{title}")
        },
        status: Status::Pass,
    }
}
fn trx_case(attrs: &[OwnedAttribute]) -> Case {
    let status = match attr(attrs, "outcome").to_lowercase().as_str() {
        "passed" => Status::Pass,
        "failed" | "error" | "timeout" | "aborted" => Status::Fail,
        _ => Status::Skip,
    };
    Case {
        id: attr(attrs, "testName").into(),
        status,
    }
}
struct Parser {
    format: Format,
    cases: Vec<Case>,
    stack: Vec<Option<usize>>,
    root: bool,
}
impl Parser {
    fn new(format: Format) -> Self {
        Self {
            format,
            cases: vec![],
            stack: vec![],
            root: false,
        }
    }
    fn start(&mut self, name: &str, attrs: &[OwnedAttribute]) -> Result<()> {
        require(self.stack.len() < 4096, "test_report_nesting_limit")?;
        if self.stack.is_empty() {
            require(!self.root, "test_report_not_valid_xml")?;
            match self.format {
                Format::Junit => require(
                    matches!(name, "testsuite" | "testsuites"),
                    "expected_junit_testsuite",
                )?,
                Format::Trx => require(name == "TestRun", "expected_dotnet_testrun")?,
            }
            self.root = true;
        }
        self.update_parent(name);
        let case = match self.format {
            Format::Junit if name == "testcase" => Some(junit_case(attrs)),
            Format::Trx if name == "UnitTestResult" => Some(trx_case(attrs)),
            _ => None,
        };
        let index = if let Some(case) = case {
            require(self.cases.len() < 50_000, "no_executed_test_cases")?;
            let n = self.cases.len();
            self.cases.push(case);
            Some(n)
        } else {
            None
        };
        self.stack.push(index);
        Ok(())
    }
    fn update_parent(&mut self, name: &str) {
        if self.format != Format::Junit {
            return;
        }
        if let Some(Some(index)) = self.stack.last() {
            let case = &mut self.cases[*index];
            if matches!(name, "failure" | "error") {
                case.status = Status::Fail;
            } else if name == "skipped" && case.status != Status::Fail {
                case.status = Status::Skip;
            }
        }
    }
    fn end(&mut self) -> Result<()> {
        self.stack
            .pop()
            .ok_or_else(|| "test_report_not_valid_xml".to_owned())
            .map(|_| ())
    }
}
fn parse(raw: &[u8], fmt: &str) -> Result<Vec<Case>> {
    guard(raw)?;
    let mut p = Parser::new(format(fmt)?);
    let config = ParserConfig2::new()
        .allow_multiple_root_elements(false)
        .max_data_length(2_000_000)
        .max_attribute_length(2_000_000);
    for item in config.create_reader(raw) {
        match item.map_err(|_| "test_report_not_valid_xml")? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => p.start(&name.local_name, &attributes)?,
            XmlEvent::EndElement { .. } => p.end()?,
            XmlEvent::EndDocument => break,
            _ => {}
        }
    }
    require(p.root && p.stack.is_empty(), "test_report_not_valid_xml")?;
    counts(&p.cases)?;
    Ok(p.cases)
}
fn counts(cases: &[Case]) -> Result<Value> {
    let pass = cases.iter().filter(|c| c.status == Status::Pass).count();
    let fail = cases.iter().filter(|c| c.status == Status::Fail).count();
    require(pass + fail > 0, "no_executed_test_cases")?;
    Ok(json!({"passed":pass,"failed":fail,"skipped":cases.len()-pass-fail,"executed":pass+fail}))
}
pub fn report_counts(raw: &[u8], fmt: &str) -> Result<Value> {
    counts(&parse(raw, fmt)?)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub report_file: PathBuf,
    pub report_sha: String,
    pub case_id: String,
    pub required: Vec<String>,
    pub fmt: String,
}
pub fn evaluate(args: Report) -> Result<Value> {
    qa::ids(&args.required)?;
    require(
        digest_ok(&args.report_sha),
        "qa_test_report_sha256_required",
    )?;
    require(
        matches!(args.fmt.as_str(), "junit" | "trx"),
        "qa_test_report_format_invalid",
    )?;
    let raw = qa::file(&args.report_file, 2_000_000)?;
    require(sha(&raw) == args.report_sha, "qa_test_report_hash_drift")?;
    let cases = parse(&raw, &args.fmt)?;
    coverage(&cases, &args.required)?;
    let checks=cases.into_iter().map(|c|json!({"id":c.id,"passed":c.status==Status::Pass,
        "source_path":format!("pinned-{}-report",args.fmt),"actual_sha256":args.report_sha,"operator":"test_report"})).collect();
    let mut result = qa::result(
        checks,
        &args.report_sha,
        &args.case_id,
        "operator_supplied_local_test_report",
    )?;
    result["tests_executed_by_importer"] = json!(false);
    result["independently_authenticated"] = json!(false);
    Ok(result)
}
fn coverage(cases: &[Case], required: &[String]) -> Result<()> {
    require(
        cases
            .iter()
            .all(|c| (1..=120).contains(&c.id.chars().count())),
        "qa_report_test_id_invalid",
    )?;
    let names: BTreeSet<_> = cases.iter().map(|c| &c.id).collect();
    require(names.len() == cases.len(), "qa_report_duplicate_test_id")?;
    require(
        names == required.iter().collect(),
        "qa_report_test_identity_mismatch",
    )
}

#[cfg(test)]
mod guard_tests {
    use super::*;
    use proptest::prelude::*;
    fn previous(raw: &[u8]) -> Result<()> {
        require(
            (1..=2_000_000).contains(&raw.len()),
            "invalid_test_report_size",
        )?;
        let normalized: Vec<_> = raw
            .iter()
            .filter(|x| **x != 0)
            .map(u8::to_ascii_uppercase)
            .collect();
        require(
            !normalized.windows(9).any(|w| w == b"<!DOCTYPE")
                && !normalized.windows(8).any(|w| w == b"<!ENTITY"),
            "xml_external_entities_forbidden",
        )
    }
    proptest! {
        #[test]
        fn streaming_guard_matches_normalized_windows(
            parts in prop::collection::vec(prop_oneof![
                any::<u8>().prop_map(|b|vec![b]),
                prop::sample::select(vec![b"<!DOCTYPE".to_vec(),b"<!entity".to_vec(),b"<".to_vec(),b"\0".to_vec(),b"<!DOC".to_vec(),b"TYPE".to_vec(),b"<<!".to_vec(),b"entity".to_vec()]),
                prop::collection::vec(any::<u8>(),0..30)
            ],0..100)
        ) {
            let raw:Vec<_>=parts.into_iter().flatten().collect();
            prop_assert_eq!(guard(&raw),previous(&raw));
        }
    }
    #[test]
    fn nul_and_case_positions_keep_previous_rejection() {
        for pattern in [b"<!DOCTYPE".as_slice(), b"<!ENTITY".as_slice()] {
            for pos in 0..=pattern.len() {
                let mut raw = pattern.to_ascii_lowercase();
                raw.insert(pos, 0);
                assert_eq!(guard(&raw), previous(&raw));
                assert!(guard(&raw).is_err());
            }
        }
        for n in [0, 1, 2_000_000, 2_000_001] {
            let raw = vec![b'x'; n];
            assert_eq!(guard(&raw), previous(&raw));
        }
    }
    #[test]
    #[ignore = "manual XML guard benchmark"]
    fn xml_guard_comparison() {
        use std::{hint::black_box, time::Instant};
        let mut cases = Vec::new();
        for (name, raw) in [
            ("ordinary", b"<testcase name=\"test\"/>".repeat(80000)),
            ("text", vec![b'a'; 2_000_000]),
            ("nul_interleaved", b"<\0t\0e\0s\0t\0>\0".repeat(150000)),
        ] {
            let mut times = [vec![], vec![]];
            for i in 0..23 {
                for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                    let t = Instant::now();
                    let result = if arm == 0 {
                        previous(black_box(&raw))
                    } else {
                        guard(black_box(&raw))
                    };
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    assert_eq!(result, Ok(()));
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
            cases.push(
                json!({"case":name,"bytes":raw.len(),"before":stats(before),"after":stats(after)}),
            );
        }
        println!(
            "XML_GUARD={}",
            json!({"pairs":21,"warmups":2,"cases":cases})
        );
    }
}
