//! Actual local CPU fixture with independent output oracle. No model calls.
//! Run normally for 3+3 trials, or with --ranked for 12+8 alternating trials.
use boiled_ballistic_core::{
    calibration::{self, Sample},
    capacity,
    common::{self, Bounds, Edges, Task, Tasks},
};
use ring::pbkdf2;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    num::NonZeroU32,
    sync::{Condvar, Mutex},
    thread,
    time::Instant,
};

const ROOTS: [&str; 4] = ["a", "b", "c", "d"];
const ITERATIONS: u32 = 180_000;
type Output = [u8; 32];
type Results = BTreeMap<String, (Output, u64)>;

fn root(id: &str) -> Output {
    let mut out = [0; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(ITERATIONS).unwrap(),
        b"ballistic-fixture",
        id.as_bytes(),
        &mut out,
    );
    out
}
fn join(values: impl IntoIterator<Item = Output>) -> Output {
    let mut h = Sha256::new();
    for value in values {
        h.update(value);
    }
    h.finalize().into()
}
fn oracle() -> BTreeMap<String, Output> {
    let mut out: BTreeMap<_, _> = ROOTS.iter().map(|id| (id.to_string(), root(id))).collect();
    out.insert("join".into(), join(ROOTS.map(|id| out[id])));
    out
}
fn elapsed(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_nanos().div_ceil(1_000_000)).unwrap()
}
fn tasks(ms: &Value) -> Tasks {
    ROOTS
        .into_iter()
        .chain(["join"])
        .map(|id| {
            let n = ms[id].as_u64().unwrap_or(1);
            (
                id.into(),
                Task {
                    duration: Bounds {
                        lower: n,
                        upper: Some(n),
                    },
                    depends_on: if id == "join" {
                        ROOTS.map(String::from).to_vec()
                    } else {
                        vec![]
                    },
                    held: false,
                },
            )
        })
        .collect()
}
fn execute(
    tasks: &Tasks,
    candidate: &Value,
    expected: &BTreeMap<String, Output>,
    trial: String,
) -> Value {
    let edges: Edges = serde_json::from_value(candidate["serialization_edges"].clone()).unwrap();
    let deps = common::dependencies(tasks, &edges).unwrap();
    common::order(&deps, None).unwrap();
    let lanes: Vec<Vec<String>> = serde_json::from_value(candidate["lanes"].clone()).unwrap();
    let results = Mutex::new(Results::new());
    let ready = Condvar::new();
    let began = Instant::now();
    thread::scope(|scope| {
        for lane in lanes {
            let deps = &deps;
            let results = &results;
            let ready = &ready;
            scope.spawn(move || {
                for id in lane {
                    let rows = ready
                        .wait_while(results.lock().unwrap(), |r| {
                            deps[&id].iter().any(|p| !r.contains_key(p))
                        })
                        .unwrap();
                    let inputs = (id == "join").then(|| ROOTS.map(|p| rows[p].0));
                    drop(rows);
                    let start = Instant::now();
                    let value = inputs.map_or_else(|| root(&id), join);
                    let ms = elapsed(start);
                    results.lock().unwrap().insert(id, (value, ms));
                    ready.notify_all();
                }
            });
        }
    });
    let wall = elapsed(began);
    let rows = results.into_inner().unwrap();
    assert_eq!(
        rows.iter()
            .map(|(id, r)| (id.clone(), r.0))
            .collect::<BTreeMap<_, _>>(),
        *expected
    );
    json!({"trial_id":trial,"wall_ms":wall,
        "task_ms":rows.iter().map(|(id,r)|(id,r.1)).collect::<BTreeMap<_,_>>(),
        "output_sha256":rows.iter().map(|(id,r)|(id,format!("{:x}",Sha256::digest(r.0)))).collect::<BTreeMap<_,_>>()})
}
struct Arm {
    workers: u64,
    tasks: Tasks,
    plan: Value,
    pilot: Value,
    trials: Vec<Value>,
}
impl Arm {
    fn new(workers: u64, ranked: bool, expected: &BTreeMap<String, Output>) -> Self {
        let initial = tasks(&Value::Null);
        let plan = capacity::schedule(&initial, workers, &vec![], None).unwrap();
        let pilot = execute(
            &initial,
            &plan["selected"],
            expected,
            format!("pilot-{workers}"),
        );
        let tasks = tasks(&pilot["task_ms"]);
        let plan = capacity::schedule(&tasks, workers, &vec![], ranked.then_some(20_000)).unwrap();
        Self {
            workers,
            tasks,
            plan,
            pilot,
            trials: vec![],
        }
    }
    fn trial(&mut self, i: usize, expected: &BTreeMap<String, Output>) {
        self.trials.push(execute(
            &self.tasks,
            &self.plan["selected"],
            expected,
            format!("{}-{i}", self.workers),
        ));
    }
    fn report(self, train: usize, ranked: bool, environment: &Value) -> Value {
        let cohort = common::digest(
            &json!({"environment":environment,"schedule":self.plan["schedule_sha256"]}),
        );
        let declared: Bounds =
            serde_json::from_value(self.plan["selected"]["window_ms"].clone()).unwrap();
        let samples: Vec<_> = self
            .trials
            .iter()
            .map(|row| Sample {
                run_id: row["trial_id"].as_str().unwrap().into(),
                task_id: "mission".into(),
                cohort: cohort.clone(),
                source_sha256: common::digest(row),
                declared,
                observed_ms: row["wall_ms"].as_u64().unwrap(),
            })
            .collect();
        let calibration = calibration::fit(
            samples[..train].to_vec(),
            samples[train..].to_vec(),
            &cohort,
            ranked.then_some(900),
        )
        .unwrap();
        let mut times: Vec<_> = samples.iter().map(|s| s.observed_ms).collect();
        times.sort_unstable();
        let median = (times[(times.len() - 1) / 2] as f64 + times[times.len() / 2] as f64) / 2.0;
        json!({"workers":self.workers,"pilot":self.pilot,"plan":self.plan,"trials":self.trials,
            "median_wall_ms":median,"calibration":calibration})
    }
}
fn main() {
    let ranked = std::env::args().skip(1).any(|a| a == "--ranked");
    let (train, holdout) = if ranked { (12, 8) } else { (3, 3) };
    let expected = oracle();
    let environment = json!({"system":std::env::consts::OS,
        "machine":std::env::consts::ARCH,"logical_cpus":thread::available_parallelism().map(|x|x.get()).ok(),
        "iterations_per_root":ITERATIONS,"roots":ROOTS.len(),"implementation":"rust-ring-pbkdf2"});
    let mut arms = [
        Arm::new(1, ranked, &expected),
        Arm::new(4, ranked, &expected),
    ];
    for i in 0..train + holdout {
        for j in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
            arms[j].trial(i, &expected);
        }
    }
    let reports = arms.map(|a| a.report(train, ranked, &environment));
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"kind":"measured_local_cpu_fixture_not_llm",
        "environment":environment,"training_per_arm":train,"holdout_per_arm":holdout,
        "arms":reports,"output_oracle_passed":true,"model_calls":0,"statistical_confidence":null}))
        .unwrap()
    );
}
