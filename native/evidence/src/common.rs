use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
pub type Result<T> = std::result::Result<T, String>;
pub fn require(ok: bool, reason: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(reason.into())
    }
}
pub fn io<T>(r: std::io::Result<T>) -> Result<T> {
    r.map_err(|e| e.to_string())
}
pub fn sql<T>(r: rusqlite::Result<T>) -> Result<T> {
    r.map_err(|e| format!("sqlite: {e}"))
}
pub fn decode<T: serde::de::DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| format!("invalid_request: {e}"))
}
pub fn sha(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}
pub fn digest_ok(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|x| x.is_ascii_digit() || (b'a'..=b'f').contains(&x))
}
pub fn linked(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                Ok(m.file_type().is_symlink() || m.file_attributes() & 0x400 != 0)
            }
            #[cfg(not(windows))]
            {
                Ok(m.file_type().is_symlink())
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}
pub fn absolute(path: &Path) -> Result<PathBuf> {
    io(path.canonicalize())
}
pub fn display(path: &Path) -> Result<String> {
    let s = path.to_str().ok_or("path_not_utf8")?;
    #[cfg(windows)]
    {
        if let Some(t) = s.strip_prefix(r"\\?\UNC\") {
            return Ok(format!(r"\\{t}"));
        }
        if let Some(t) = s.strip_prefix(r"\\?\") {
            return Ok(t.to_owned());
        }
    }
    Ok(s.to_owned())
}
pub fn check_roots(path: &Path, roots: &[PathBuf]) -> Result<()> {
    Roots::new(roots)?.admit(&absolute(path)?)
}
pub struct Roots(Vec<PathBuf>);
impl Roots {
    pub fn new(paths: &[PathBuf]) -> Result<Self> {
        Ok(Self(
            paths.iter().map(|p| absolute(p)).collect::<Result<_>>()?,
        ))
    }
    fn admit(&self, canonical: &Path) -> Result<()> {
        require(
            self.0.is_empty() || self.0.iter().any(|r| canonical.starts_with(r)),
            "evidence_rag_source_outside_allowed_roots",
        )
    }
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Identity {
    dev: u64,
    id: u64,
    pub(crate) links: u64,
}
#[cfg(windows)]
pub(crate) fn identity(file: &File) -> Result<Identity> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(Identity {
        dev: info.dwVolumeSerialNumber as u64,
        id: ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
        links: info.nNumberOfLinks as u64,
    })
}
#[cfg(unix)]
pub(crate) fn identity(file: &File) -> Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    let m = io(file.metadata())?;
    Ok(Identity {
        dev: m.dev(),
        id: m.ino(),
        links: m.nlink(),
    })
}
#[cfg(not(any(unix, windows)))]
pub(crate) fn identity(_: &File) -> Result<Identity> {
    Err("unsupported_file_identity_platform".into())
}
pub fn bounded(
    path: &Path,
    max: u64,
    min: u64,
    single_link_error: Option<&str>,
    unsafe_reason: &str,
    size_reason: &str,
) -> Result<Vec<u8>> {
    bounded_prefixed(
        path,
        max,
        min,
        single_link_error,
        unsafe_reason,
        size_reason,
        0,
    )
}
pub(crate) fn bounded_prefixed(
    path: &Path,
    max: u64,
    min: u64,
    single_link_error: Option<&str>,
    unsafe_reason: &str,
    size_reason: &str,
    prefix: usize,
) -> Result<Vec<u8>> {
    require(!linked(path)? && path.is_file(), unsafe_reason)?;
    let mut f = io(File::open(path))?;
    let before = io(f.metadata())?;
    let id = identity(&f)?;
    require(
        before.is_file() && before.len() >= min && before.len() <= max,
        size_reason,
    )?;
    if let Some(reason) = single_link_error {
        require(id.links == 1, reason)?;
    }
    let capacity = usize::try_from(before.len())
        .ok()
        .and_then(|n| n.checked_add(prefix))
        .ok_or(size_reason)?;
    let mut raw = Vec::with_capacity(capacity);
    raw.resize(prefix, 0);
    io((&mut f).take(max + 1).read_to_end(&mut raw))?;
    let after = io(f.metadata())?;
    require(
        (raw.len() - prefix) as u64 == before.len()
            && after.len() == before.len()
            && before.modified().ok() == after.modified().ok()
            && id == identity(&f)?,
        "file_changed_during_read",
    )?;
    require(
        !linked(path)? && id == identity(&io(File::open(path))?)?,
        "file_changed_during_read",
    )?;
    Ok(raw)
}
pub fn source(
    path: &Path,
    pin: Option<&str>,
    roots: &[PathBuf],
    drift: &str,
) -> Result<(PathBuf, Vec<u8>)> {
    source_guarded(path, pin, &Roots::new(roots)?, drift)
}
pub(crate) fn source_guarded(
    path: &Path,
    pin: Option<&str>,
    roots: &Roots,
    drift: &str,
) -> Result<(PathBuf, Vec<u8>)> {
    read_source(
        path,
        pin,
        roots,
        drift,
        "skill_rag_source_unavailable_or_unsafe",
    )
}
fn read_source(
    path: &Path,
    pin: Option<&str>,
    roots: &Roots,
    drift: &str,
    unsafe_reason: &str,
) -> Result<(PathBuf, Vec<u8>)> {
    let canonical = absolute(path).map_err(|_| unsafe_reason.to_owned())?;
    roots.admit(&canonical)?;
    let raw = bounded(path, 96_000, 0, None, unsafe_reason, unsafe_reason)?;
    require(pin.is_none_or(|p| p.is_empty() || sha(&raw) == p), drift)?;
    Ok((canonical, raw))
}
pub fn source_verified(path: &Path, pin: &str, roots: &[PathBuf]) -> Result<Vec<u8>> {
    source_verified_guarded(path, pin, &Roots::new(roots)?)
}
pub fn source_verified_guarded(path: &Path, pin: &str, roots: &Roots) -> Result<Vec<u8>> {
    require(path.is_absolute(), "evidence_rag_source_missing_or_unsafe")?;
    require(
        digest_ok(pin),
        "skill_rag_source_sha_drift_reindex_required",
    )?;
    read_source(
        path,
        Some(pin),
        roots,
        "skill_rag_source_sha_drift_reindex_required",
        "evidence_rag_source_missing_or_unsafe",
    )
    .map(|(_, raw)| raw)
}
pub fn safe_relative(value: &str, sensitive: bool) -> Result<PathBuf> {
    require(
        !value.is_empty() && !value.contains(['\\', ':', '\0']) && !value.starts_with('/'),
        "invalid_worker_relative_path",
    )?;
    require(value.chars().count() <= 400, "worker_path_too_long")?;
    let parts: Vec<_> = value.split('/').collect();
    require(
        parts.len() <= 15 && parts.iter().all(|p| valid_part(p, sensitive)),
        "unsafe_or_sensitive_worker_path",
    )?;
    Ok(PathBuf::from(value))
}
fn valid_part(p: &str, sensitive: bool) -> bool {
    let q = p.to_ascii_lowercase();
    let stem = q.split('.').next().unwrap_or("");
    let reserved = matches!(stem, "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    if p.is_empty() || matches!(p, "." | "..") || p.ends_with([' ', '.']) || reserved {
        return false;
    }
    !sensitive
        || !(matches!(
            q.as_str(),
            ".git"
                | ".codex"
                | ".claude"
                | "__pycache__"
                | ".venv"
                | "node_modules"
                | ".env"
                | "id_rsa"
                | "id_ed25519"
        ) || q.starts_with(".env.")
            || [".pem", ".p12", ".pfx", ".key"]
                .iter()
                .any(|x| q.ends_with(x)))
}
pub fn fields<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().ok_or_else(|| format!("invalid_{key}"))
}
pub fn arr<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    v[key].as_array().ok_or_else(|| format!("invalid_{key}"))
}
