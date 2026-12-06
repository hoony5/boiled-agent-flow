//! Process-lifetime OS file locks. The registry stores real acquired handles,
//! not a mutex-based substitute for an interprocess lock.
use crate::{common::*, owned_io};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions, TryLockError},
    io::{Seek, SeekFrom, Write},
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
fn safe(path: &Path) -> Result<()> {
    owned_io::location(path, "unsafe_writer_lock")?;
    require(
        !linked(owned_io::parent(owned_io::parent(path)))?,
        "unsafe_writer_lock",
    )
}
fn identity_check(path: &Path, file: &File) -> Result<()> {
    safe(path)?;
    let m = io(file.metadata())?;
    let id = identity(file)?;
    require(m.is_file() && id.links == 1, "unsafe_writer_lock")?;
    require(
        identity(&io(File::open(path))?)? == id,
        "unsafe_writer_lock",
    )
}
fn open(path: &Path) -> Result<File> {
    safe(path)?;
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = io(opts.open(path))?;
    identity_check(path, &file)?;
    Ok(file)
}
fn acquire(file: &File, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(_)) => return Err("writer_lock_system_error".into()),
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        require(!remaining.is_zero(), "writer_lock_timeout")?;
        thread::sleep(remaining.min(Duration::from_millis(50)));
        require(Instant::now() < deadline, "writer_lock_timeout")?;
    }
}
pub struct WriterLock(File);
impl WriterLock {
    pub fn acquire(run: &Path, timeout_ms: u64) -> Result<Self> {
        require(
            (1..=30_000).contains(&timeout_ms),
            "invalid_writer_lock_timeout",
        )?;
        let path = run.join(".agent-flow.lock");
        let mut file = open(&path)?;
        acquire(&file, Duration::from_millis(timeout_ms))?;
        identity_check(&path, &file)?;
        if io(file.metadata())?.len() == 0 {
            io(file.seek(SeekFrom::Start(0)))?;
            io(file.write_all(b"\0"))?;
            io(file.sync_all())?;
        }
        Ok(Self(file))
    }
}
impl Drop for WriterLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
static NEXT: AtomicU64 = AtomicU64::new(1);
static LOCKS: OnceLock<Mutex<BTreeMap<u64, WriterLock>>> = OnceLock::new();
fn registry() -> &'static Mutex<BTreeMap<u64, WriterLock>> {
    LOCKS.get_or_init(|| Mutex::new(BTreeMap::new()))
}
pub fn request(v: Value) -> Result<Value> {
    match fields(&v, "action")? {
        "acquire" => {
            let timeout = v["timeout_ms"]
                .as_u64()
                .ok_or("invalid_writer_lock_timeout")?;
            let lock = WriterLock::acquire(Path::new(fields(&v, "run")?), timeout)?;
            let key = NEXT
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .map_err(|_| "writer_lock_handle_exhausted")?;
            registry()
                .lock()
                .map_err(|_| "writer_lock_registry_error")?
                .insert(key, lock);
            Ok(json!(key))
        }
        "release" => {
            let key = v["handle"].as_u64().ok_or("invalid_writer_lock_handle")?;
            let held = registry()
                .lock()
                .map_err(|_| "writer_lock_registry_error")?
                .remove(&key);
            require(held.is_some(), "invalid_writer_lock_handle")?;
            drop(held);
            Ok(Value::Null)
        }
        _ => Err("invalid_writer_lock_action".into()),
    }
}
