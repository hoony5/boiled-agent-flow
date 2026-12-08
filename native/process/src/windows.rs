use crate::Result;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    mem::{size_of, zeroed},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::*,
    System::{
        Console::*, Diagnostics::ToolHelp::*, JobObjects::*, Pipes::*,
        RemoteDesktop::ProcessIdToSessionId, Threading::*,
    },
};

fn need(ok: bool, err: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(err)
    }
}
fn owned(h: HANDLE, err: &'static str) -> Result<OwnedHandle> {
    need(!h.is_null() && h != INVALID_HANDLE_VALUE, err)?;
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}
fn raw(h: &OwnedHandle) -> HANDLE {
    h.as_raw_handle()
}
fn wide(s: &str) -> Result<Vec<u16>> {
    need(!s.contains('\0'), "invalid_process_string")?;
    Ok(s.encode_utf16().chain([0]).collect())
}
fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().ok_or("invalid_process_request")
}
fn number(v: &Value, key: &str) -> Result<u64> {
    v[key].as_u64().ok_or("invalid_process_request")
}
fn pid(v: &Value, key: &str) -> Result<u32> {
    let p = u32::try_from(number(v, key)?).map_err(|_| "relay_job_invalid_owner_pid")?;
    need(p != 0, "relay_job_invalid_owner_pid")?;
    Ok(p)
}
fn open_process(p: u32) -> Result<OwnedHandle> {
    owned(
        unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                p,
            )
        },
        "relay_job_owner_handle_unavailable",
    )
}
fn creation(h: HANDLE) -> Result<u64> {
    let (mut a, mut b, mut c, mut d) = unsafe {
        (
            zeroed::<FILETIME>(),
            zeroed::<FILETIME>(),
            zeroed::<FILETIME>(),
            zeroed::<FILETIME>(),
        )
    };
    need(
        unsafe { GetProcessTimes(h, &mut a, &mut b, &mut c, &mut d) } != 0,
        "relay_job_owner_creation_unavailable",
    )?;
    Ok((a.dwHighDateTime as u64) << 32 | a.dwLowDateTime as u64)
}
fn running(h: HANDLE) -> Result<bool> {
    match unsafe { WaitForSingleObject(h, 0) } {
        WAIT_OBJECT_0 => Ok(false),
        WAIT_TIMEOUT => Ok(true),
        _ => Err("relay_job_prior_owner_status_unknown"),
    }
}
fn current_identity() -> Result<Value> {
    Ok(json!([
        unsafe { GetCurrentProcessId() },
        creation(unsafe { GetCurrentProcess() })?
    ]))
}
fn session_id() -> Result<Value> {
    let mut s = 0;
    need(
        unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut s) } != 0,
        "relay_job_session_identity_unavailable",
    )?;
    Ok(json!(s))
}
fn actual_parent() -> Result<u32> {
    let snap = owned(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) },
        "relay_job_owner_parent_unavailable",
    )?;
    let mut row: PROCESSENTRY32W = unsafe { zeroed() };
    row.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let me = unsafe { GetCurrentProcessId() };
    let mut ok = unsafe { Process32FirstW(raw(&snap), &mut row) };
    while ok != 0 {
        if row.th32ProcessID == me {
            return Ok(row.th32ParentProcessID);
        }
        ok = unsafe { Process32NextW(raw(&snap), &mut row) };
    }
    Err("relay_job_owner_parent_unavailable")
}
fn parent(p: u32, created: u64) -> Result<OwnedHandle> {
    need(actual_parent()? == p, "relay_job_owner_not_actual_parent")?;
    let h = open_process(p)?;
    need(
        creation(raw(&h))? == created,
        "relay_job_owner_pid_reused_or_changed",
    )?;
    Ok(h)
}
fn prior_gone(p: u32, created: u64) -> Result<Value> {
    let h = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            p,
        )
    };
    if h.is_null() {
        return match unsafe { GetLastError() } {
            87 | 1168 => Ok(json!(true)),
            _ => Err("relay_job_prior_owner_status_unknown"),
        };
    }
    let h = owned(h, "relay_job_prior_owner_status_unknown")?;
    Ok(json!(creation(raw(&h))? != created || !running(raw(&h))?))
}
fn name(s: &str) -> Result<Vec<u16>> {
    let tail = s
        .strip_prefix("Local\\AgentFlowRelay_")
        .ok_or("relay_job_name_invalid")?;
    need(
        tail.len() == 32
            && tail
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')),
        "relay_job_name_invalid",
    )?;
    wide(s)
}
fn make_job(n: Option<&str>) -> Result<OwnedHandle> {
    let n = n.map(name).transpose()?;
    unsafe {
        SetLastError(0);
    }
    let h = unsafe { CreateJobObjectW(null(), n.as_ref().map_or(null(), |x| x.as_ptr())) };
    let err = unsafe { GetLastError() };
    let h = owned(h, "relay_job_create_failed")?;
    need(
        n.is_none() || err != ERROR_ALREADY_EXISTS,
        "relay_job_name_already_exists",
    )?;
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    need(
        unsafe {
            SetInformationJobObject(
                raw(&h),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&limits) as u32,
            )
        } != 0,
        "relay_job_kill_on_close_unavailable",
    )?;
    Ok(h)
}
fn count(job: HANDLE) -> Result<u32> {
    let mut a: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { zeroed() };
    need(
        unsafe {
            QueryInformationJobObject(
                job,
                JobObjectBasicAccountingInformation,
                (&mut a as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of_val(&a) as u32,
                null_mut(),
            )
        } != 0,
        "relay_job_accounting_query_failed",
    )?;
    Ok(a.ActiveProcesses)
}
// Job active accounting can reach zero before every individual process
// object is signaled. Retain query/synchronize handles for the members
// observed before termination; never kill or wait on an unverified PID.
fn member_pids(job: HANDLE) -> Result<Vec<usize>> {
    let header = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList);
    let mut capacity = (count(job)? as usize).saturating_add(16);
    loop {
        let bytes = capacity
            .checked_mul(size_of::<usize>())
            .and_then(|n| n.checked_add(header))
            .ok_or("native_process_member_list_failed")?;
        let size = u32::try_from(bytes).map_err(|_| "native_process_member_list_failed")?;
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let ptr = storage
            .as_mut_ptr()
            .cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
        let ok = unsafe {
            QueryInformationJobObject(
                job,
                JobObjectBasicProcessIdList,
                ptr.cast(),
                size,
                null_mut(),
            )
        };
        if ok != 0 {
            let n = unsafe { (*ptr).NumberOfProcessIdsInList } as usize;
            need(n <= capacity, "native_process_member_list_failed")?;
            let ids = unsafe {
                std::slice::from_raw_parts(
                    storage.as_ptr().cast::<u8>().add(header).cast::<usize>(),
                    n,
                )
            };
            return Ok(ids.to_vec());
        }
        need(
            unsafe { GetLastError() } == ERROR_MORE_DATA,
            "native_process_member_list_failed",
        )?;
        let assigned = unsafe { (*ptr).NumberOfAssignedProcesses } as usize;
        capacity = capacity
            .checked_mul(2)
            .ok_or("native_process_member_list_failed")?
            .max(assigned);
    }
}
fn member_handles(job: HANDLE) -> Result<Vec<OwnedHandle>> {
    let mut handles = Vec::new();
    for p in member_pids(job)? {
        let p = u32::try_from(p).map_err(|_| "native_process_member_identity_unverified")?;
        let h = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                p,
            )
        };
        if h.is_null() {
            if matches!(unsafe { GetLastError() }, 87 | 1168) {
                continue;
            }
            return Err("native_process_member_identity_unverified");
        }
        let h = owned(h, "native_process_member_identity_unverified")?;
        let mut member = 0;
        need(
            unsafe { IsProcessInJob(raw(&h), job, &mut member) } != 0,
            "native_process_member_identity_unverified",
        )?;
        if member != 0 {
            handles.push(h);
        }
    }
    Ok(handles)
}
fn await_exit(h: HANDLE, end: Instant, reason: &'static str) -> Result<()> {
    let left = end
        .saturating_duration_since(Instant::now())
        .as_millis()
        .min(5000) as u32;
    need(
        unsafe { WaitForSingleObject(h, left) } == WAIT_OBJECT_0,
        reason,
    )
}
fn active(n: &str) -> Result<Value> {
    let n = name(n)?;
    let h = unsafe { OpenJobObjectW(4, 0, n.as_ptr()) };
    if h.is_null() {
        return if unsafe { GetLastError() } == 2 {
            Ok(Value::Null)
        } else {
            Err("relay_job_prior_job_access_unknown")
        };
    }
    Ok(json!(count(raw(&owned(
        h,
        "relay_job_prior_job_access_unknown"
    )?))?))
}
// Standard MS C runtime argv quoting, including empty arguments and trailing
// backslashes. The executable is also pinned by lpApplicationName.
pub(crate) fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    let mut slashes = 0usize;
    for c in s.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        if c == '"' {
            out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
        } else {
            out.extend(std::iter::repeat_n('\\', slashes));
        }
        slashes = 0;
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}
fn argv(v: &Value) -> Result<(Vec<u16>, Vec<u16>)> {
    let args = v
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or("invalid_process_argv")?;
    let values = args
        .iter()
        .map(|a| a.as_str().ok_or("invalid_process_argv"))
        .collect::<Result<Vec<_>>>()?;
    let exe = Path::new(values[0]);
    need(
        exe.is_absolute()
            && exe
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.eq_ignore_ascii_case("exe")),
        "native_process_requires_absolute_exe",
    )?;
    let app = wide(values[0])?;
    let cmd = wide(
        &values
            .iter()
            .map(|x| quote(x))
            .collect::<Vec<_>>()
            .join(" "),
    )?;
    need(cmd.len() <= 32767, "native_process_command_line_too_large")?;
    Ok((app, cmd))
}
fn inheritable(h: HANDLE) -> Result<OwnedHandle> {
    let mut target = null_mut();
    let me = unsafe { GetCurrentProcess() };
    need(
        unsafe { DuplicateHandle(me, h, me, &mut target, 0, 1, DUPLICATE_SAME_ACCESS) } != 0,
        "native_process_stdio_unavailable",
    )?;
    owned(target, "native_process_stdio_unavailable")
}
fn out_handle(v: &Value, key: &str, std: STD_HANDLE) -> Result<OwnedHandle> {
    let h = if v[key].is_null() {
        unsafe { GetStdHandle(std) }
    } else {
        usize::try_from(number(v, key)?).map_err(|_| "invalid_process_stdio")? as HANDLE
    };
    inheritable(h)
}
fn input(gate: bool) -> Result<OwnedHandle> {
    if !gate {
        let file = wide("NUL")?;
        let handle = owned(
            unsafe {
                CreateFileW(
                    file.as_ptr(),
                    FILE_GENERIC_READ,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    null_mut(),
                )
            },
            "native_process_stdin_unavailable",
        )?;
        return inheritable(raw(&handle));
    }
    let (mut reader, mut writer) = (null_mut(), null_mut());
    need(
        unsafe { CreatePipe(&mut reader, &mut writer, null(), 0) } != 0,
        "native_process_gate_pipe_failed",
    )?;
    let reader = owned(reader, "native_process_gate_pipe_failed")?;
    let writer = owned(writer, "native_process_gate_pipe_failed")?;
    let mut n = 0;
    need(
        unsafe { WriteFile(raw(&writer), b"G".as_ptr(), 1, &mut n, null_mut()) } != 0 && n == 1,
        "native_process_gate_write_failed",
    )?;
    drop(writer);
    inheritable(raw(&reader))
}
fn child_input(v: &Value) -> Result<OwnedHandle> {
    let gate = v["gate"].as_bool().ok_or("invalid_process_gate")?;
    if v["stdin"].is_null() {
        return input(gate);
    }
    need(!gate, "invalid_process_stdin_gate_pair")?;
    let h = usize::try_from(number(v, "stdin")?).map_err(|_| "invalid_process_stdio")? as HANDLE;
    need(
        !h.is_null() && h != INVALID_HANDLE_VALUE,
        "invalid_process_stdio",
    )?;
    inheritable(h)
}
// An explicit environment never inherits ambient credentials. The existing
// host allowlists use ASCII variable names and Unicode values.
fn environment(v: &Value) -> Result<Option<Vec<u16>>> {
    if v.is_null() {
        return Ok(None);
    }
    let values = v.as_object().ok_or("invalid_process_environment")?;
    let mut sorted = BTreeMap::new();
    for (key, value) in values {
        need(
            !key.is_empty() && key.bytes().all(|b| b.is_ascii() && b != 0 && b != b'='),
            "invalid_process_environment",
        )?;
        let value = value.as_str().ok_or("invalid_process_environment")?;
        need(!value.contains('\0'), "invalid_process_environment")?;
        need(
            sorted
                .insert(key.to_ascii_uppercase(), (key, value))
                .is_none(),
            "duplicate_process_environment",
        )?;
    }
    let mut block = Vec::new();
    for (_, (key, value)) in sorted {
        block.extend(key.encode_utf16());
        block.push(b'=' as u16);
        block.extend(value.encode_utf16());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(Some(block))
}
struct Attributes {
    storage: Vec<usize>,
}
impl Attributes {
    fn new() -> Result<Self> {
        let mut bytes = 0usize;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes);
        }
        need(bytes > 0, "native_process_attribute_size_failed")?;
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        need(
            unsafe {
                InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(), 2, 0, &mut bytes)
            } != 0,
            "native_process_attribute_init_failed",
        )?;
        Ok(Self { storage })
    }
    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.storage.as_mut_ptr().cast()
    }
    fn set(&mut self, attr: u32, handles: &[HANDLE]) -> Result<()> {
        need(
            unsafe {
                UpdateProcThreadAttribute(
                    self.ptr(),
                    0,
                    attr as usize,
                    handles.as_ptr().cast(),
                    size_of_val(handles),
                    null_mut(),
                    null(),
                )
            } != 0,
            "native_process_attribute_failed",
        )
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.ptr());
        }
    }
}
struct Child {
    process: OwnedHandle,
    thread: Option<OwnedHandle>,
    pid: u32,
}
fn spawn(job: HANDLE, v: &Value) -> Result<Child> {
    let (app, mut cmd) = argv(&v["argv"])?;
    let cwd = if v["cwd"].is_null() {
        None
    } else {
        let s = field(v, "cwd")?;
        need(Path::new(s).is_absolute(), "invalid_process_cwd")?;
        Some(wide(s)?)
    };
    let stdin = child_input(v)?;
    let env = environment(&v["env"])?;
    let stdout = out_handle(v, "stdout", STD_OUTPUT_HANDLE)?;
    let stderr = out_handle(v, "stderr", STD_ERROR_HANDLE)?;
    let handles = [raw(&stdin), raw(&stdout), raw(&stderr)];
    let jobs = [job];
    let mut attrs = Attributes::new()?;
    attrs.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
    attrs.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
    let mut info: STARTUPINFOEXW = unsafe { zeroed() };
    info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.StartupInfo.hStdInput = handles[0];
    info.StartupInfo.hStdOutput = handles[1];
    info.StartupInfo.hStdError = handles[2];
    info.lpAttributeList = attrs.ptr();
    let mut p: PROCESS_INFORMATION = unsafe { zeroed() };
    need(
        unsafe {
            CreateProcessW(
                app.as_ptr(),
                cmd.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_SUSPENDED
                    | EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_NO_WINDOW
                    | CREATE_UNICODE_ENVIRONMENT,
                env.as_ref().map_or(null(), |b| b.as_ptr().cast()),
                cwd.as_ref().map_or(null(), |s| s.as_ptr()),
                &info.StartupInfo,
                &mut p,
            )
        } != 0,
        "native_process_contained_creation_failed",
    )?;
    let child = Child {
        process: owned(p.hProcess, "native_process_handle_missing")?,
        thread: Some(owned(p.hThread, "native_process_thread_missing")?),
        pid: p.dwProcessId,
    };
    let mut member = 0;
    need(
        unsafe { IsProcessInJob(raw(&child.process), job, &mut member) } != 0 && member != 0,
        "relay_job_child_assignment_failed",
    )?;
    Ok(child)
}
fn exit_code(child: &Child) -> Result<u32> {
    let mut code = 0;
    need(
        unsafe { GetExitCodeProcess(raw(&child.process), &mut code) } != 0,
        "native_process_exit_code_unavailable",
    )?;
    Ok(code)
}
#[derive(PartialEq, Eq)]
enum StopState {
    Open,
    Unverified,
    Verified,
}
struct Guard {
    job: OwnedHandle,
    owner: Option<OwnedHandle>,
    child: Option<Child>,
    attempted: bool,
    stop_state: StopState,
}
impl Guard {
    fn new(v: &Value) -> Result<Self> {
        let owner = if v["owner_pid"].is_null() && v["owner_created"].is_null() {
            None
        } else {
            Some(parent(pid(v, "owner_pid")?, number(v, "owner_created")?)?)
        };
        let n = if v["name"].is_null() {
            None
        } else {
            Some(field(v, "name")?)
        };
        let job = make_job(n)?;
        Ok(Self {
            job,
            owner,
            child: None,
            attempted: false,
            stop_state: StopState::Open,
        })
    }
    fn owner_running(&self) -> Result<bool> {
        self.owner.as_ref().map_or(Ok(true), |h| running(raw(h)))
    }
    fn child(&self) -> Result<&Child> {
        self.child.as_ref().ok_or("native_process_child_missing")
    }
    fn start(&mut self, v: &Value) -> Result<Value> {
        need(!self.attempted, "native_process_child_already_created")?;
        self.attempted = true;
        need(self.owner_running()?, "relay_job_owner_exited")?;
        let child = spawn(raw(&self.job), v)?;
        let pid = child.pid;
        self.child = Some(child);
        Ok(json!(pid))
    }
    fn resume(&mut self) -> Result<Value> {
        need(
            self.stop_state == StopState::Open,
            "native_process_stop_requested",
        )?;
        if !self.owner_running()? {
            return Ok(json!(false));
        }
        let child = self.child.as_mut().ok_or("native_process_child_missing")?;
        let handle = child
            .thread
            .take()
            .ok_or("native_process_already_resumed")?;
        // A failed or anomalous resume never leads to another launch.
        need(
            unsafe { ResumeThread(raw(&handle)) } == 1,
            "native_process_resume_failed",
        )?;
        Ok(json!(true))
    }
    fn poll(&self) -> Result<Value> {
        let child = self.child()?;
        if running(raw(&child.process))? {
            Ok(Value::Null)
        } else {
            Ok(json!(exit_code(child)?))
        }
    }
    fn wait(&self, ms: u32) -> Result<Value> {
        let child = self.child()?;
        match unsafe { WaitForSingleObject(raw(&child.process), ms) } {
            WAIT_OBJECT_0 => Ok(json!(exit_code(child)?)),
            WAIT_TIMEOUT => Ok(Value::Null),
            _ => Err("native_process_wait_failed"),
        }
    }
    fn wait_owner(&self) -> Result<Value> {
        let child = self.child()?;
        let parent = self.owner.as_ref().ok_or("native_process_owner_missing")?;
        let handles = [raw(parent), raw(&child.process)];
        match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) } {
            WAIT_OBJECT_0 => Ok(json!({"outcome":"owner_exited","exit_code":null})),
            1 => Ok(json!({"outcome":"child_exited","exit_code":exit_code(child)?})),
            _ => Err("relay_job_parent_child_wait_failed"),
        }
    }
    fn stop(&mut self) -> Result<()> {
        if self.stop_state == StopState::Verified {
            return Ok(());
        }
        // A stop is terminal even if no child has been created.
        self.attempted = true;
        self.stop_state = StopState::Unverified;
        self.drain()?;
        self.stop_state = StopState::Verified;
        Ok(())
    }
    fn drain(&self) -> Result<()> {
        let job = raw(&self.job);
        let observed = member_handles(job);
        if count(job) != Ok(0) {
            need(
                unsafe { TerminateJobObject(job, 1) } != 0,
                "native_process_tree_termination_failed",
            )?;
        }
        let end = Instant::now() + Duration::from_secs(5);
        while count(job)? != 0 {
            need(
                Instant::now() < end,
                "native_process_tree_termination_unverified",
            )?;
            thread::sleep(Duration::from_millis(10));
        }
        for member in &observed? {
            await_exit(
                raw(member),
                end,
                "native_process_member_termination_unverified",
            )?;
        }
        if let Some(child) = self.child.as_ref() {
            await_exit(
                raw(&child.process),
                end,
                "native_process_root_termination_unverified",
            )?;
        }
        Ok(())
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        // Best effort on unwinding; the non-inheritable kill-on-close Job
        // handle remains the final kernel-level crash boundary.
        if self.stop_state != StopState::Verified {
            unsafe {
                TerminateJobObject(raw(&self.job), 1);
            }
        }
    }
}
type Shared = Arc<Mutex<Guard>>;
static NEXT: AtomicU64 = AtomicU64::new(1);
static GUARDS: OnceLock<Mutex<BTreeMap<u64, Shared>>> = OnceLock::new();
fn guards() -> &'static Mutex<BTreeMap<u64, Shared>> {
    GUARDS.get_or_init(|| Mutex::new(BTreeMap::new()))
}
fn create(v: &Value) -> Result<Value> {
    let guard = Guard::new(v)?;
    let id = NEXT
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| "native_process_handle_exhausted")?;
    guards()
        .lock()
        .map_err(|_| "native_process_registry_error")?
        .insert(id, Arc::new(Mutex::new(guard)));
    Ok(json!(id))
}
fn close(id: u64) -> Result<Value> {
    let item = guards()
        .lock()
        .map_err(|_| "native_process_registry_error")?
        .remove(&id)
        .ok_or("invalid_process_handle")?;
    let mut guard = item.lock().map_err(|_| "native_process_guard_error")?;
    guard.stop()?;
    Ok(Value::Null)
}
fn call(op: &str, v: &Value) -> Result<Value> {
    let id = number(v, "handle")?;
    if op == "close" {
        return close(id);
    }
    let item = guards()
        .lock()
        .map_err(|_| "native_process_registry_error")?
        .get(&id)
        .cloned()
        .ok_or("invalid_process_handle")?;
    let mut guard = item.lock().map_err(|_| "native_process_guard_error")?;
    match op {
        "spawn" => guard.start(v),
        "resume" => guard.resume(),
        "poll" => guard.poll(),
        "owner_running" => Ok(json!(guard.owner_running()?)),
        "wait" => guard
            .wait(u32::try_from(number(v, "timeout_ms")?).map_err(|_| "invalid_process_timeout")?),
        "wait_owner" => guard.wait_owner(),
        "kill" => {
            guard.stop()?;
            guard.poll()
        }
        _ => Err("invalid_process_operation"),
    }
}
pub fn execute(v: &Value) -> Result<Value> {
    match field(v, "op")? {
        "current_identity" => current_identity(),
        "current_session" => session_id(),
        "prior_owner_gone" => prior_gone(pid(v, "pid")?, number(v, "created")?),
        "active_job_processes" => active(field(v, "name")?),
        "create" => create(v),
        op => call(op, v),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn successful_drain_is_terminal_and_idempotent() {
        let mut guard = Guard::new(&json!({})).unwrap();
        guard.stop().unwrap();
        assert!(guard.stop_state == StopState::Verified);
        assert!(guard.attempted);
        guard.stop().unwrap();
        assert_eq!(
            guard.start(&json!({})).unwrap_err(),
            "native_process_child_already_created"
        );
        assert_eq!(guard.resume().unwrap_err(), "native_process_stop_requested");
    }
    #[test]
    fn unverified_stop_cannot_resume() {
        let mut guard = Guard::new(&json!({})).unwrap();
        guard.stop_state = StopState::Unverified;
        assert_eq!(guard.resume().unwrap_err(), "native_process_stop_requested");
    }
    #[test]
    fn quote_empty_quotes_and_trailing_backslash() {
        assert_eq!(quote(""), "\"\"");
        assert_eq!(quote("a b"), "\"a b\"");
        assert_eq!(quote("a\"b"), "\"a\\\"b\"");
        assert_eq!(quote("a\\"), "\"a\\\\\"");
    }
    #[test]
    fn names_and_duplicate_jobs() {
        assert!(make_job(Some("Local\\other")).is_err());
        let n = "Local\\AgentFlowRelay_00112233445566778899aabbccddeeff";
        let h = make_job(Some(n)).unwrap();
        assert_eq!(active(n).unwrap(), 0);
        assert!(make_job(Some(n)).is_err());
        drop(h);
        assert!(active(n).unwrap().is_null());
    }
    #[test]
    fn current_identity_is_os_bound() {
        let id = current_identity().unwrap();
        let p = id[0].as_u64().unwrap() as u32;
        let c = id[1].as_u64().unwrap();
        assert_eq!(prior_gone(p, c).unwrap(), false);
        assert_eq!(prior_gone(p, c + 1).unwrap(), true);
        assert!(parent(p, c).is_err());
    }
    #[test]
    fn environment_is_explicit_sorted_unicode_and_double_terminated() {
        let v = json!({"z":"\u{ac00}", "a":"x"});
        let block = environment(&v).unwrap().unwrap();
        assert_eq!(
            block,
            "a=x\0z=\u{ac00}\0\0".encode_utf16().collect::<Vec<_>>()
        );
        assert_eq!(environment(&json!({})).unwrap(), Some(vec![0, 0]));
        assert_eq!(environment(&Value::Null).unwrap(), None);
        for bad in [
            json!({"Path":"a","PATH":"b"}),
            json!({"a=b":"x"}),
            json!({"a":"x\0y"}),
            json!({"a":1}),
        ] {
            assert!(environment(&bad).is_err());
        }
    }
}
