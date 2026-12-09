//! Native Ballistic JSON API and C ABI. No network, clock, or worker dispatch.
pub mod calibration;
pub mod capacity;
pub mod common;
mod search;
pub mod trajectory;

use common::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::ffi::{c_char, CString};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Project {
        tasks: Tasks,
        replay: trajectory::Replay,
        #[serde(default)]
        serialization_edges: Edges,
        #[serde(default)]
        as_of_ms: Option<u64>,
    },
    Replay {
        tasks: Tasks,
        events: Vec<trajectory::Event>,
        #[serde(default)]
        serialization_edges: Edges,
        #[serde(default)]
        as_of_ms: Option<u64>,
    },
    Observe {
        meta: trajectory::ReplayMeta,
        current: trajectory::Observations,
        event: trajectory::Event,
    },
    Schedule {
        tasks: Tasks,
        max_workers: u64,
        #[serde(default)]
        serialization_edges: Edges,
        #[serde(default)]
        node_budget: Option<u64>,
    },
    Compare {
        tasks: Tasks,
        max_workers: u64,
        #[serde(default)]
        serialization_edges: Edges,
        #[serde(default)]
        node_budget: Option<u64>,
    },
    Remaining {
        tasks: Tasks,
        replay: trajectory::Replay,
        max_workers: u64,
        #[serde(default)]
        serialization_edges: Edges,
        #[serde(default)]
        as_of_ms: Option<u64>,
    },
    FromProjection {
        tasks: Tasks,
        projection: Value,
        max_workers: u64,
        #[serde(default)]
        serialization_edges: Edges,
    },
    Fit {
        training: Vec<calibration::Sample>,
        holdout: Vec<calibration::Sample>,
        cohort: String,
        #[serde(default)]
        target_per_mille: Option<u64>,
        #[serde(default)]
        empirical: bool,
        #[serde(default)]
        measurement_resolution_ms: Option<u64>,
    },
    Adjusted {
        bounds: Bounds,
        correction: Option<calibration::Correction>,
    },
    Graph {
        tasks: Tasks,
        #[serde(default)]
        serialization_edges: Edges,
    },
    Order {
        dependencies: Deps,
    },
    Window {
        duration: Value,
        parents: Vec<Value>,
    },
}
fn numeric_add(a: &Value, b: &Value) -> Result<Value> {
    if let (Some(a), Some(b)) = (a.as_u64(), b.as_u64()) {
        return Ok(json!(add(a, b)?));
    }
    let n = a.as_f64().ok_or("invalid_duration_bounds")?
        + b.as_f64().ok_or("invalid_duration_bounds")?;
    require(n.is_finite() && n >= 0.0, "duration_overflow")?;
    Ok(json!(n))
}
fn numeric_max<'a>(values: impl IntoIterator<Item = &'a Value>) -> Value {
    let mut max: Option<&Value> = None;
    for v in values {
        if max.is_none_or(|m| numeric_greater(v, m)) {
            max = Some(v);
        }
    }
    max.cloned().unwrap_or(json!(0))
}
fn validate_interval(lower: &Value, upper: &Value) -> Result<()> {
    let valid = |v: &Value| v.as_f64().is_some_and(|n| n.is_finite() && n >= 0.0);
    require(
        valid(lower) && (upper.is_null() || (valid(upper) && !numeric_greater(lower, upper))),
        "invalid_duration_bounds",
    )
}

// Both operands have already been checked as finite, nonnegative numbers.
// Compare integers before any conversion that could erase low bits.
fn numeric_greater(a: &Value, b: &Value) -> bool {
    use std::cmp::Ordering;
    match (a.as_u64(), b.as_u64()) {
        (Some(a), Some(b)) => a > b,
        (Some(a), None) => integer_float_cmp(a, b.as_f64().unwrap()) == Ordering::Greater,
        (None, Some(b)) => integer_float_cmp(b, a.as_f64().unwrap()) == Ordering::Less,
        (None, None) => a.as_f64().unwrap() > b.as_f64().unwrap(),
    }
}

fn integer_float_cmp(n: u64, f: f64) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if f >= u64::MAX as f64 {
        return Ordering::Less;
    }
    n.cmp(&(f as u64)).then_with(|| {
        if f.fract() > 0.0 {
            Ordering::Less
        } else {
            Ordering::Equal
        }
    })
}
fn legacy_window(duration: Value, parents: Vec<Value>) -> Result<Value> {
    validate_interval(&duration["lower"], &duration["upper"])?;
    for p in &parents {
        validate_interval(&p["earliest_finish"], &p["latest_finish"])?;
    }
    let lo = numeric_max(parents.iter().map(|p| &p["earliest_finish"]));
    let hi = if parents.iter().any(|p| p["latest_finish"].is_null()) {
        Value::Null
    } else {
        numeric_max(parents.iter().map(|p| &p["latest_finish"]))
    };
    let end = if hi.is_null() || duration["upper"].is_null() {
        Value::Null
    } else {
        numeric_add(&hi, &duration["upper"])?
    };
    let finish = numeric_add(&lo, &duration["lower"])?;
    require(
        end.is_null() || !numeric_greater(&finish, &end),
        "duration_overflow",
    )?;
    Ok(json!({"earliest_start":lo,"latest_start":hi,"earliest_finish":finish,"latest_finish":end}))
}
pub fn execute(request: Value) -> Result<Value> {
    match decode::<Request>(request)? {
        Request::Project {
            tasks,
            replay,
            serialization_edges,
            as_of_ms,
        } => trajectory::project(&tasks, &replay, &serialization_edges, as_of_ms),
        Request::Replay {
            tasks,
            events,
            serialization_edges,
            as_of_ms,
        } => {
            let mut replay = trajectory::Replay::empty(&tasks);
            for e in &events {
                replay.consume(e)?;
            }
            trajectory::project(&tasks, &replay, &serialization_edges, as_of_ms)
        }
        Request::Observe {
            meta,
            current,
            event,
        } => {
            let (meta, updates) = trajectory::apply(meta, &current, &event)?;
            Ok(json!({"meta":meta,"updates":updates}))
        }
        Request::Schedule {
            tasks,
            max_workers,
            serialization_edges,
            node_budget,
        } => capacity::schedule(&tasks, max_workers, &serialization_edges, node_budget),
        Request::Compare {
            tasks,
            max_workers,
            serialization_edges,
            node_budget,
        } => capacity::compare(&tasks, max_workers, &serialization_edges, node_budget),
        Request::Remaining {
            tasks,
            replay,
            max_workers,
            serialization_edges,
            as_of_ms,
        } => {
            let projection = trajectory::project(&tasks, &replay, &serialization_edges, as_of_ms)?;
            capacity::from_projection(&tasks, &serialization_edges, &projection, max_workers)
        }
        Request::FromProjection {
            tasks,
            projection,
            max_workers,
            serialization_edges,
        } => capacity::from_projection(&tasks, &serialization_edges, &projection, max_workers),
        Request::Fit {
            training,
            holdout,
            cohort,
            target_per_mille,
            empirical,
            measurement_resolution_ms,
        } => {
            if empirical {
                calibration::empirical(
                    training,
                    holdout,
                    &cohort,
                    target_per_mille.ok_or("empirical_calibration_target_required")?,
                    measurement_resolution_ms.ok_or("empirical_measurement_resolution_required")?,
                )
            } else {
                require(
                    measurement_resolution_ms.is_none(),
                    "empirical_calibration_mode_required",
                )?;
                calibration::fit(training, holdout, &cohort, target_per_mille)
            }
        }
        Request::Adjusted { bounds, correction } => {
            Ok(json!(calibration::adjusted(bounds, correction)?))
        }
        Request::Graph {
            tasks,
            serialization_edges,
        } => {
            let deps = dependencies(&tasks, &serialization_edges)?;
            order(&deps, None)?;
            Ok(json!(deps))
        }
        Request::Order { dependencies: deps } => {
            require(
                deps.iter()
                    .all(|(id, ps)| !ps.contains(id) && ps.iter().all(|p| deps.contains_key(p))),
                "unknown_or_self_dependency",
            )?;
            Ok(json!(order(&deps, None)?))
        }
        Request::Window { duration, parents } => legacy_window(duration, parents),
    }
}
const MAX_INPUT: usize = 64 * 1024 * 1024;
pub fn respond(input: &[u8]) -> Value {
    let result = std::panic::catch_unwind(|| {
        require(input.len() <= MAX_INPUT, "request_too_large")?;
        let value =
            boiled_json_input::parse(input, MAX_INPUT).map_err(|e| format!("invalid_json: {e}"))?;
        execute(value)
    });
    match result {
        Ok(Ok(value)) => json!({"ok":true,"result":value}),
        Ok(Err(reason)) => json!({"ok":false,"error":reason}),
        Err(_) => json!({"ok":false,"error":"internal_native_error"}),
    }
}
/// ABI version for callers. Build artifacts are never selected from the CWD.
#[no_mangle]
pub extern "C" fn ballistic_abi_version() -> u32 {
    1
}
/// # Safety
/// input must point to len readable bytes, valid until the call returns.
/// Return is an owned NUL-terminated UTF-8 JSON string; release exactly once
/// with ballistic_free, in the same loaded library.
#[no_mangle]
pub unsafe extern "C" fn ballistic_run(input: *const u8, len: usize) -> *mut c_char {
    let reply = if input.is_null() || len > MAX_INPUT {
        json!({"ok":false,"error":"invalid_input_buffer"})
    } else {
        respond(unsafe { std::slice::from_raw_parts(input, len) })
    };
    CString::new(reply.to_string())
        .expect("JSON contains no literal NUL")
        .into_raw()
}
/// # Safety
/// ptr is null or an outstanding pointer from ballistic_run.
#[no_mangle]
pub unsafe extern "C" fn ballistic_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}
