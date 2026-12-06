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
pub fn read(run: &Path, relative: &str, include_bytes: bool) -> Result<Value> {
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
    let bytes = bounded(
        &target,
        MAX_BYTES,
        0,
        Some("unsafe_artifact_path"),
        "unsafe_artifact_path",
        "artifact_must_be_local_file_inside_run_artifacts",
    )?;
    parts(&root, &name)?;
    let receipt = json!({"path":relative,"size":bytes.len(),"sha256":sha(&bytes)});
    Ok(if include_bytes {
        json!({"receipt":receipt,"raw_base64":STANDARD.encode(bytes)})
    } else {
        receipt
    })
}
