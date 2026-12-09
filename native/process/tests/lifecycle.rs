use boiled_process::execute;
use serde_json::json;

#[test]
fn process_abi_rejects_ambiguous_operation_before_platform_dispatch() {
    use std::ffi::CStr;
    let raw = br#"{"op":"invalid","op":"current_identity"}"#;
    let ptr = unsafe { boiled_process::process_request(raw.as_ptr(), raw.len()) };
    assert!(!ptr.is_null());
    let value: serde_json::Value =
        serde_json::from_slice(unsafe { CStr::from_ptr(ptr).to_bytes() }).unwrap();
    unsafe { boiled_process::process_free(ptr) };
    assert_eq!(value, json!({"ok":false,"error":"invalid_process_request"}));
}

#[cfg(not(windows))]
#[test]
fn unsupported_platform_is_rejected_natively() {
    assert_eq!(
        execute(json!({"op":"create"})).unwrap_err(),
        "relay_job_guard_windows_only"
    );
}

#[cfg(windows)]
mod windows {
    use super::*;
    use serde_json::Value;
    use std::{
        env,
        fs::{self, File},
        io::{Read, Write},
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        path::{Path, PathBuf},
        process::Command,
        ptr::null_mut,
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;

    // The test executable itself is the native child fixture. No interpreter.
    #[test]
    fn child_entry() {
        let Ok(mode) = env::var("AF_NATIVE_TEST_MODE") else {
            return;
        };
        let root = PathBuf::from(env::var_os("AF_NATIVE_TEST_ROOT").unwrap());
        match mode.as_str() {
            "touch" => fs::write(root.join("started"), b"ok").unwrap(),
            "echo" => {
                let mut data = Vec::new();
                std::io::stdin().read_to_end(&mut data).unwrap();
                fs::write(root.join("stdin.bin"), data).unwrap();
                println!(
                    "AF_RECEIPT:{}",
                    json!({"cwd":env::current_dir().unwrap(),
                    "explicit":env::var("AF_EXPLICIT").ok(),"ambient_path":env::var("PATH").ok()})
                );
                eprintln!("AF_STDERR:distinct");
            }
            "tree" => {
                let mut descendant = Command::new(env::current_exe().unwrap())
                    .args(["--exact", "windows::child_entry", "--nocapture"])
                    .env("AF_NATIVE_TEST_MODE", "descendant")
                    .spawn()
                    .unwrap();
                let until = Instant::now() + Duration::from_secs(5);
                while !root.join("child-ready").exists() && Instant::now() < until {
                    thread::sleep(Duration::from_millis(5));
                }
                assert!(root.join("child-ready").exists());
                let _ = descendant.wait();
            }
            "descendant" => {
                fs::write(root.join("child-ready"), b"ready").unwrap();
                thread::sleep(Duration::from_secs(3));
                fs::write(root.join("escaped"), b"bad").unwrap();
            }
            _ => panic!("invalid fixture mode"),
        }
    }

    struct Job(u64);
    impl Job {
        fn new() -> Self {
            Self(execute(json!({"op":"create"})).unwrap().as_u64().unwrap())
        }
        fn op(&self, op: &str) -> Result<Value, &'static str> {
            execute(json!({"op":op,"handle":self.0}))
        }
        fn spawn(
            &self,
            root: &Path,
            mode: &str,
            stdin: Option<u64>,
            out: &File,
            err: &File,
        ) -> Value {
            execute(json!({"op":"spawn","handle":self.0,
                "argv":[env::current_exe().unwrap(),"--exact","windows::child_entry","--nocapture"],
                "cwd":root, "gate":false,
                "stdin":stdin,"stdout":out.as_raw_handle() as usize as u64,
                "stderr":err.as_raw_handle() as usize as u64,
                "env":{"SystemRoot":env::var("SystemRoot").unwrap(),"AF_NATIVE_TEST_ROOT":root,
                    "AF_NATIVE_TEST_MODE":mode,"AF_EXPLICIT":"가나"}}))
            .unwrap()
        }
        fn wait(&self) {
            assert_eq!(self.op("resume").unwrap(), true);
            assert_eq!(
                execute(json!({"op":"wait","handle":self.0,"timeout_ms":5000})).unwrap(),
                0
            );
        }
    }
    impl Drop for Job {
        fn drop(&mut self) {
            let _ = self.op("close");
        }
    }
    fn file(root: &Path, name: &str) -> File {
        File::options()
            .write(true)
            .create_new(true)
            .open(root.join(name))
            .unwrap()
    }

    #[test]
    fn real_suspended_start_and_close_before_release() {
        let d = tempfile::tempdir().unwrap();
        let out = file(d.path(), "out");
        let j = Job::new();
        j.spawn(d.path(), "touch", None, &out, &out);
        thread::sleep(Duration::from_millis(100));
        assert!(j.op("poll").unwrap().is_null());
        assert!(!d.path().join("started").exists());
        j.wait();
        assert_eq!(fs::read(d.path().join("started")).unwrap(), b"ok");
        fs::remove_file(d.path().join("started")).unwrap();
        let j2 = Job::new();
        j2.spawn(d.path(), "touch", None, &out, &out);
        drop(j2);
        assert!(!d.path().join("started").exists());
    }
    #[test]
    fn raw_stdin_explicit_environment_and_split_output() {
        let d = tempfile::tempdir().unwrap();
        let out = file(d.path(), "stdout");
        let err = file(d.path(), "stderr");
        let (mut read, mut write) = (null_mut(), null_mut());
        assert_ne!(
            unsafe { CreatePipe(&mut read, &mut write, null_mut(), 0) },
            0
        );
        let reader = unsafe { OwnedHandle::from_raw_handle(read) };
        let mut writer = File::from(unsafe { OwnedHandle::from_raw_handle(write) });
        let j = Job::new();
        j.spawn(
            d.path(),
            "echo",
            Some(reader.as_raw_handle() as usize as u64),
            &out,
            &err,
        );
        drop(reader);
        assert_eq!(j.op("resume").unwrap(), true);
        let data = b"raw\x00\xff\r\n".repeat(10000);
        writer.write_all(&data).unwrap();
        drop(writer);
        assert_eq!(
            execute(json!({"op":"wait","handle":j.0,"timeout_ms":5000})).unwrap(),
            0
        );
        assert_eq!(fs::read(d.path().join("stdin.bin")).unwrap(), data);
        let stdout = fs::read_to_string(d.path().join("stdout")).unwrap();
        let receipt: Value = serde_json::from_str(
            stdout
                .lines()
                .find_map(|l| l.strip_prefix("AF_RECEIPT:"))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            PathBuf::from(receipt["cwd"].as_str().unwrap())
                .canonicalize()
                .unwrap(),
            d.path().canonicalize().unwrap()
        );
        assert_eq!(receipt["explicit"], "가나");
        assert!(receipt["ambient_path"].is_null());
        assert!(fs::read_to_string(d.path().join("stderr"))
            .unwrap()
            .contains("AF_STDERR:distinct"));
    }
    #[test]
    fn kill_drains_real_descendant_and_is_terminal() {
        let d = tempfile::tempdir().unwrap();
        let out = file(d.path(), "out");
        let j = Job::new();
        j.spawn(d.path(), "tree", None, &out, &out);
        assert_eq!(j.op("resume").unwrap(), true);
        let until = Instant::now() + Duration::from_secs(5);
        while !d.path().join("child-ready").exists() && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(d.path().join("child-ready").exists());
        let code = j.op("kill").unwrap();
        assert_ne!(code, 0);
        assert_eq!(j.op("kill").unwrap(), code);
        assert_eq!(j.op("poll").unwrap(), code);
        assert!(j.op("resume").unwrap_err().contains("stop_requested"));
        assert!(!d.path().join("escaped").exists());
    }
    #[test]
    fn malformed_spawn_is_never_retried() {
        for (fields, reason) in [
            (json!({"argv":["not-absolute"]}), "absolute_exe"),
            (
                json!({"env":{"Path":"a","PATH":"b"}}),
                "duplicate_process_environment",
            ),
            (json!({"env":{"A=B":"x"}}), "invalid_process_environment"),
            (
                json!({"gate":true,"stdin":1}),
                "invalid_process_stdin_gate_pair",
            ),
            (json!({"gate":false,"stdin":0}), "invalid_process_stdio"),
        ] {
            let j = Job::new();
            let mut v = json!({"op":"spawn","handle":j.0,"gate":false,"argv":[env::current_exe().unwrap()]});
            v.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            assert!(execute(v.clone()).unwrap_err().contains(reason), "{reason}");
            assert!(execute(v).unwrap_err().contains("already_created"));
        }
    }
}
