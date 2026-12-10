//! Owned-file operations for cooperating callers. Authorization and the writer
//! transaction belong to the host. No path check is an adversarial OS sandbox.
use crate::common::*;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub const MAX_BYTES: u64 = 10_000_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stamp {
    identity: Identity,
    size: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    changed: (i64, i64),
}

pub(crate) fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
pub(crate) fn location(path: &Path, reason: &str) -> Result<()> {
    require(
        !linked(path)? && !linked(parent(path))? && parent(path).is_dir(),
        reason,
    )
}
fn fingerprint(file: &File, reason: &str) -> Result<Stamp> {
    let m = io(file.metadata())?;
    let id = identity(file)?;
    require(m.is_file() && id.links == 1, reason)?;
    Ok(Stamp {
        identity: id,
        size: m.len(),
        modified: io(m.modified())?,
        #[cfg(unix)]
        changed: {
            use std::os::unix::fs::MetadataExt;
            (m.ctime(), m.ctime_nsec())
        },
    })
}
pub fn inspect(path: &Path) -> Result<Option<Stamp>> {
    location(path, "unsafe_owned_file")?;
    match fs::symlink_metadata(path) {
        Ok(m) => {
            require(m.is_file(), "unsafe_owned_file")?;
            let f = io(File::open(path))?;
            let stamp = fingerprint(&f, "unsafe_owned_file")?;
            location(path, "unsafe_owned_file")?;
            Ok(Some(stamp))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
fn check(path: &Path, expected: &Option<Stamp>, reason: &str) -> Result<()> {
    require(
        inspect(path).map_err(|_| reason.to_owned())? == *expected,
        reason,
    )
}
pub fn read(path: &Path, maximum: u64) -> Result<Vec<u8>> {
    read_prefixed(path, maximum, 0)
}
pub(crate) fn read_prefixed(path: &Path, maximum: u64, prefix: usize) -> Result<Vec<u8>> {
    require(maximum <= MAX_BYTES, "owned_read_limit")?;
    let expected = inspect(path)?.ok_or("unsafe_owned_file")?;
    require(expected.size <= maximum, "owned_read_limit")?;
    let mut file = io(File::open(path))?;
    require(
        fingerprint(&file, "unsafe_owned_file")? == expected,
        "owned_file_changed",
    )?;
    let mut bytes = Vec::with_capacity(expected.size as usize + prefix);
    bytes.resize(prefix, 0);
    io((&mut file).take(maximum + 1).read_to_end(&mut bytes))?;
    require(
        (bytes.len() - prefix) as u64 == expected.size
            && fingerprint(&file, "unsafe_owned_file")? == expected,
        "owned_file_changed",
    )?;
    check(path, &Some(expected), "owned_file_changed")?;
    Ok(bytes)
}
// A parser can stop early, but file-boundary validation must still cover
// the entire guarded read. The inner Result is withheld until the outer
// file identity/size checks pass.
pub(crate) fn read_guarded_stream<T>(
    path: &Path,
    maximum: u64,
    consume: impl FnOnce(&mut dyn Read) -> Result<T>,
) -> Result<Result<T>> {
    require(maximum <= MAX_BYTES, "owned_read_limit")?;
    let expected = inspect(path)?.ok_or("unsafe_owned_file")?;
    require(expected.size <= maximum, "owned_read_limit")?;
    let mut file = io(File::open(path))?;
    require(
        fingerprint(&file, "unsafe_owned_file")? == expected,
        "owned_file_changed",
    )?;
    struct Track<R> {
        reader: R,
        error: Option<String>,
    }
    impl<R: Read> Read for Track<R> {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let result = self.reader.read(out);
            if let Err(e) = &result {
                if e.kind() != std::io::ErrorKind::Interrupted && self.error.is_none() {
                    self.error = Some(e.to_string());
                }
            }
            result
        }
    }
    let mut reader = Track {
        reader: (&mut file).take(maximum + 1),
        error: None,
    };
    let result = consume(&mut reader);
    if let Some(e) = reader.error.take() {
        return Err(e);
    }
    // Preserve full-file read/error precedence even on a rejected record.
    io(std::io::copy(&mut reader, &mut std::io::sink()))?;
    let count = maximum + 1 - reader.reader.limit();
    drop(reader);
    require(
        count == expected.size && fingerprint(&file, "unsafe_owned_file")? == expected,
        "owned_file_changed",
    )?;
    check(path, &Some(expected), "owned_file_changed")?;
    Ok(result)
}

pub fn create(path: &Path, raw: &[u8]) -> Result<Stamp> {
    require(raw.len() as u64 <= MAX_BYTES, "owned_write_limit")?;
    location(path, "unsafe_owned_file")?;
    let mut options = OpenOptions::new();
    options.write(true).read(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = io(options.open(path))?;
    let initial = fingerprint(&file, "unsafe_owned_file")?;
    check(path, &Some(initial), "owned_file_changed")?;
    io(file.write_all(raw))?;
    io(file.sync_all())?;
    let stamp = fingerprint(&file, "unsafe_owned_file")?;
    require(stamp.size == raw.len() as u64, "owned_file_changed")?;
    check(path, &Some(stamp.clone()), "owned_file_changed")?;
    drop(file);
    let final_stamp = inspect(path)?.ok_or("owned_file_changed")?;
    require(
        final_stamp.identity == stamp.identity && final_stamp.size == stamp.size,
        "owned_file_changed",
    )?;
    Ok(final_stamp)
}
pub fn pending_path(path: &Path) -> Result<PathBuf> {
    let mut name = path.file_name().ok_or("unsafe_owned_file")?.to_os_string();
    name.push(".pending");
    Ok(path.with_file_name(name))
}
pub(crate) fn move_new(from: &Path, to: &Path, reason: &str) -> Result<()> {
    // tempfile's no-clobber primitive uses the platform's safe publication
    // path. Disable automatic cleanup: this is already-owned durable evidence,
    // not disposable temporary data. Failed moves must retain the source.
    let mut path = io(tempfile::TempPath::try_from_path(from.to_owned()))?;
    path.disable_cleanup(true);
    path.persist_noclobber(to).map_err(|_| reason.to_owned())
}
pub fn publish(path: &Path, expected: Option<Stamp>, pending: Stamp) -> Result<()> {
    let staged = pending_path(path)?;
    check(&staged, &Some(pending), "pending_file_must_be_reconciled")?;
    check(path, &expected, "json_destination_changed")?;
    if expected.is_some() {
        io(fs::rename(&staged, path))?;
    } else {
        move_new(&staged, path, "json_destination_changed")?;
    }
    Ok(())
}
pub fn append(path: &Path, raw: &[u8], maximum: u64) -> Result<()> {
    require(
        maximum <= MAX_BYTES && raw.len() as u64 <= maximum,
        "owned_append_limit",
    )?;
    let expected = inspect(path)?;
    let Some(old) = expected else {
        create(path, raw)?;
        return Ok(());
    };
    require(
        old.size
            .checked_add(raw.len() as u64)
            .is_some_and(|n| n <= maximum),
        "owned_append_limit",
    )?;
    let mut file = io(OpenOptions::new().read(true).append(true).open(path))?;
    require(
        fingerprint(&file, "unsafe_owned_file")? == old,
        "owned_file_changed",
    )?;
    check(path, &Some(old.clone()), "owned_file_changed")?;
    io(file.write_all(raw))?;
    io(file.sync_all())?;
    let new = fingerprint(&file, "unsafe_owned_file")?;
    require(
        new.identity == old.identity && new.size == old.size + raw.len() as u64,
        "owned_file_changed",
    )?;
    check(path, &Some(new), "owned_file_changed")
}

#[cfg(test)]
mod guarded_stream_tests {
    use super::*;
    #[test]
    fn file_boundary_failure_precedes_parser_failure() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("segment");
        fs::write(&path, b"first\nsecond\n").unwrap();
        let result = read_guarded_stream(&path, 128, |r| {
            let mut prefix = [0u8; 2];
            io(r.read_exact(&mut prefix))?;
            // A cooperating writer changed the size during this read.
            fs::write(&path, b"changed length").unwrap();
            Err::<(), String>("parser_error".into())
        });
        assert_eq!(result.unwrap_err(), "owned_file_changed");
    }
    #[test]
    fn early_consumer_failure_still_validates_complete_read() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("segment");
        fs::write(&path, b"first\nsecond\n").unwrap();
        let result =
            read_guarded_stream(&path, 128, |_| Err::<(), String>("parser_error".into())).unwrap();
        assert_eq!(result.unwrap_err(), "parser_error");
        assert!(read_guarded_stream(&path, 1, |_| Ok(())).is_err());
    }
}
