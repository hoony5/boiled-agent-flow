//! Bounded journal file operations. The caller holds its authorized writer lock.
use crate::{common::*, owned_io};
use std::{
    fs,
    path::{Path, PathBuf},
};

const ACTIVE: &str = "events.ndjson";
const ARCHIVE: &str = "event-segments";
pub const LEGACY_LIMIT: u64 = 5_000_000;
pub const EVENT_LIMIT: u64 = 600_000;

fn root(run: &Path) -> Result<()> {
    require(
        run.is_dir() && !linked(run)? && !linked(owned_io::parent(run))?,
        "unsafe_event_segments",
    )
}
fn name_valid(s: &str) -> bool {
    s.len() == 17 && s.ends_with(".ndjson") && s.as_bytes()[..10].iter().all(u8::is_ascii_digit)
}
pub fn parts(run: &Path, max_segments: usize) -> Result<Vec<PathBuf>> {
    root(run)?;
    require(max_segments <= 1024, "invalid_event_segments")?;
    let folder = run.join(ARCHIVE);
    require(
        !linked(&folder)? && (!folder.exists() || folder.is_dir()),
        "unsafe_event_segments",
    )?;
    let mut result = Vec::new();
    if folder.exists() {
        for entry in io(fs::read_dir(&folder))? {
            let path = io(entry)?.path();
            require(
                result.len() < max_segments
                    && path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(name_valid),
                "invalid_event_segments",
            )?;
            require(!linked(&path)? && path.is_file(), "invalid_event_journal")?;
            result.push(path);
        }
    }
    result.sort();
    result.push(run.join(ACTIVE));
    Ok(result)
}
pub fn part_exists(path: &Path) -> Result<bool> {
    let stamp = owned_io::inspect(path).map_err(|_| "invalid_event_journal")?;
    if stamp.is_some() {
        require(
            io(fs::metadata(path))?.len() <= LEGACY_LIMIT,
            "invalid_event_journal",
        )?;
    }
    Ok(stamp.is_some())
}
pub fn rotate(
    run: &Path,
    seq: u64,
    needed: u64,
    segment_bytes: u64,
    max_segments: usize,
) -> Result<()> {
    root(run)?;
    require(
        (1..=LEGACY_LIMIT).contains(&segment_bytes)
            && needed <= EVENT_LIMIT
            && max_segments <= 1024,
        "invalid_event_segments",
    )?;
    let active = run.join(ACTIVE);
    if !part_exists(&active)? {
        return Ok(());
    }
    let size = io(fs::metadata(&active))?.len();
    if size + needed <= segment_bytes {
        return Ok(());
    }
    require(
        parts(run, 1024)?.len() - 1 < max_segments,
        "event_segment_capacity_exceeded",
    )?;
    require(seq > 0 && seq <= 9_999_999_999, "invalid_event_segments")?;
    let folder = run.join(ARCHIVE);
    if !folder.exists() {
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut builder = builder;
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
            builder
        };
        io(builder.create(&folder))?;
    }
    require(
        !linked(&folder)? && folder.is_dir(),
        "unsafe_event_segments",
    )?;
    let dest = folder.join(format!("{seq:010}.ndjson"));
    require(!dest.exists() && !linked(&dest)?, "event_segment_collision")?;
    owned_io::move_new(&active, &dest, "event_segment_collision")
}
pub fn append(run: &Path, raw: &[u8]) -> Result<()> {
    root(run)?;
    require(raw.len() as u64 <= EVENT_LIMIT, "event_too_large")?;
    require(
        raw.last() == Some(&b'\n') && !raw[..raw.len() - 1].contains(&b'\n'),
        "invalid_event_record",
    )?;
    let row = crate::strict_json::parse_preserving(raw, EVENT_LIMIT as usize)
        .map_err(|_| "invalid_event_record")?;
    require(
        row.is_object()
            && row["seq"].as_u64().is_some_and(|n| n > 0)
            && row["digest"].as_str().is_some_and(digest_ok),
        "invalid_event_record",
    )?;
    owned_io::append(&run.join(ACTIVE), raw, LEGACY_LIMIT)
}
