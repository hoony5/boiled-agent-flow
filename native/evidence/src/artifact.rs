//! Bounded artifact receipts, with the same native read/identity guard as QA.
use crate::common::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
pub const MAX_BYTES: u64 = 10_000_000;
fn parts(root: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for part in relative.components() {
        path.push(part);
        require(!linked(&path)?, "unsafe_artifact_path")?;
    }
    Ok(path)
}
fn read_bytes(run: &Path, relative: &str, prefix: usize) -> Result<Vec<u8>> {
    require(
        !relative.is_empty() && !relative.contains('\0'),
        "invalid_artifact_path",
    )?;
    let name = safe_relative(relative, true).map_err(|_| "unsafe_artifact_path")?;
    let base = run.join("artifacts");
    let parent = run
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    require(
        !linked(run)? && !linked(parent)? && !linked(&base)? && base.is_dir(),
        "unsafe_artifact_root",
    )?;
    let root = absolute(&base)?;
    let target = parts(&root, &name)?;
    require(
        target.is_file() && absolute(&target)?.starts_with(&root),
        "artifact_must_be_local_file_inside_run_artifacts",
    )?;
    let bytes = bounded_prefixed(
        &target,
        MAX_BYTES,
        0,
        Some("unsafe_artifact_path"),
        "unsafe_artifact_path",
        "artifact_must_be_local_file_inside_run_artifacts",
        prefix,
    )?;
    parts(&root, &name)?;
    Ok(bytes)
}

fn receipt(relative: &str, bytes: &[u8]) -> Value {
    json!({"path":relative,"size":bytes.len(),"sha256":sha(bytes)})
}

pub fn read(run: &Path, relative: &str, include_bytes: bool) -> Result<Value> {
    let bytes = read_bytes(run, relative, 0)?;
    let receipt = receipt(relative, &bytes);
    Ok(if include_bytes {
        json!({"receipt":receipt,"raw_base64":STANDARD.encode(bytes)})
    } else {
        receipt
    })
}

/// Binary snapshot: 64 ASCII digest bytes followed by the exact artifact.
/// Validate any pinned receipt before interpreting JSON.
pub fn read_owned(
    run: &Path,
    relative: &str,
    expected: Option<&Value>,
    strict_json: bool,
) -> Result<Vec<u8>> {
    read_prefixed(run, relative, expected, strict_json, 0)
}

pub(crate) fn read_prefixed(
    run: &Path,
    relative: &str,
    expected: Option<&Value>,
    strict_json: bool,
    status_bytes: usize,
) -> Result<Vec<u8>> {
    let prefix = status_bytes + 64;
    let mut snapshot = read_bytes(run, relative, prefix)?;
    let bytes = &snapshot[prefix..];
    let digest = sha(&bytes);
    if let Some(pin) = expected {
        require(
            *pin == json!({"path":relative,"size":bytes.len(),"sha256":digest}),
            "artifact_receipt_drift",
        )?;
    }
    if strict_json {
        require(bytes.len() <= 2_000_000, "invalid_json_path")?;
        crate::strict_json::object(bytes)?;
    }
    snapshot[status_bytes..prefix].copy_from_slice(digest.as_bytes());
    Ok(snapshot)
}
