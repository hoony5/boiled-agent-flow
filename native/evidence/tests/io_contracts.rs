use boiled_evidence_core::{journal_io, owned_io, writer_lock::WriterLock};
use std::fs;
use tempfile::tempdir;

#[test]
fn owned_read_preserves_bytes_and_rejects_aliases() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("state.json");
    let raw = b"{\"n\":1e-07,\"big\":9007199254740993123456789}\r\n";
    owned_io::create(&path, raw).unwrap();
    assert_eq!(owned_io::read(&path, 1024).unwrap(), raw);
    assert!(owned_io::read(&path, 1).is_err());
    assert!(owned_io::create(&path, b"overwrite").is_err());
    assert_eq!(fs::read(&path).unwrap(), raw);
    fs::hard_link(&path, dir.path().join("alias.json")).unwrap();
    assert!(owned_io::read(&path, 1024).is_err());
}
#[test]
fn publication_preserves_original_on_drift_and_pending_on_failure() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("state.json");
    owned_io::create(&path, b"old").unwrap();
    let expected = owned_io::inspect(&path).unwrap();
    let pending = owned_io::pending_path(&path).unwrap();
    let stamp = owned_io::create(&pending, b"new").unwrap();
    fs::write(&path, b"other writer").unwrap();
    assert_eq!(
        owned_io::publish(&path, expected, stamp.clone()).unwrap_err(),
        "json_destination_changed"
    );
    assert_eq!(fs::read(&path).unwrap(), b"other writer");
    assert_eq!(fs::read(&pending).unwrap(), b"new");
    owned_io::publish(&path, owned_io::inspect(&path).unwrap(), stamp).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
    assert!(!pending.exists());
}
#[test]
fn new_destination_and_pending_collision_never_clobber() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("state.json");
    let pending = owned_io::pending_path(&path).unwrap();
    let stamp = owned_io::create(&pending, b"new").unwrap();
    owned_io::create(&path, b"original").unwrap();
    assert!(owned_io::publish(&path, None, stamp.clone()).is_err());
    assert_eq!(fs::read(&pending).unwrap(), b"new");
    assert_eq!(fs::read(&path).unwrap(), b"original");
    fs::remove_file(&path).unwrap();
    owned_io::publish(&path, None, stamp).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
    assert!(!pending.exists());
}
fn event(seq: u64) -> Vec<u8> {
    format!("{{\"seq\":{seq},\"digest\":\"{}\"}}\n", "a".repeat(64)).into_bytes()
}
#[test]
fn journal_rotation_is_bounded_and_archive_is_immutable() {
    let dir = tempdir().unwrap();
    let run = dir.path();
    let first = event(1);
    let second = event(2);
    journal_io::append(run, &first).unwrap();
    assert_eq!(
        journal_io::rotate(run, 1, second.len() as u64, 1, 0).unwrap_err(),
        "event_segment_capacity_exceeded"
    );
    assert_eq!(fs::read(run.join("events.ndjson")).unwrap(), first);
    assert!(!run.join("event-segments").exists());
    journal_io::rotate(run, 1, second.len() as u64, 1, 1).unwrap();
    journal_io::append(run, &second).unwrap();
    let parts = journal_io::parts(run, 1).unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(fs::read(&parts[0]).unwrap(), first);
    assert_eq!(fs::read(&parts[1]).unwrap(), second);
    assert!(journal_io::append(run, b"{\"seq\":3}").is_err());
    assert_eq!(fs::read(&parts[1]).unwrap(), second);
}
#[test]
fn lock_rejects_hardlinks_and_releases() {
    let dir = tempdir().unwrap();
    let run = dir.path();
    let lock = WriterLock::acquire(run, 100).unwrap();
    assert_eq!(fs::metadata(run.join(".agent-flow.lock")).unwrap().len(), 1);
    assert!(WriterLock::acquire(run, 20).is_err());
    drop(lock);
    let lock = WriterLock::acquire(run, 100).unwrap();
    drop(lock);
    let original = run.join("original");
    fs::rename(run.join(".agent-flow.lock"), &original).unwrap();
    fs::hard_link(&original, run.join(".agent-flow.lock")).unwrap();
    assert!(WriterLock::acquire(run, 100).is_err());
    assert_eq!(fs::read(&original).unwrap(), b"\0");
}
