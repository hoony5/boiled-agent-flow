# Optional Windows owned-process library (v0.20.0)

This separate crate is execution-capable, unlike the offline evidence and Ballistic crates. Build with Cargo.lock (Windows 10/11 with creation-time Job list support; tested Windows x64 with Rust 1.94.1).

~~~sh
cargo build --release --locked --manifest-path native/process/Cargo.toml
cargo test --release --locked --manifest-path native/process/Cargo.toml
~~~

It is a local containment primitive, not authorization or a sandbox. The caller must own the executable, argv, cwd, environment, standard output/error handles, resource admission and receipt protocol. It never selects a provider or calls a remote API by itself. Other platforms return the Windows-only error. No fallback runs an uncontained process.

## C ABI v2

process_abi_version() returns 2. Rebuild the DLL when upgrading from v1: a v1 library does not enforce the new explicit environment/stdin fields, so the compatibility loader refuses it. process_request(input,len) takes a synchronous borrowed UTF-8 JSON request (at most 1 MiB) and returns a NUL-terminated JSON envelope {ok,result} or {ok,error}. Release once with process_free. Handles are process-local identifiers, not OS handles or credentials.

| Operation | Additional fields / result |
|---|---|
| current_identity | Returns [current PID, creation FILETIME] |
| current_session | Returns Windows session ID |
| prior_owner_gone | pid, created; checks OS exit or creation mismatch |
| active_job_processes | name; active member count or null if absent |
| create | optional name, optional owner_pid and owner_created pair; returns owned handle |
| spawn | handle, argv (absolute EXE), optional absolute cwd, gate boolean, optional stdin/stdout/stderr raw handles, optional env object; returns PID of suspended member |
| owner_running | handle; checks retained actual parent handle (true for ownerless local Job) |
| resume | handle; resumes once after owner check; false when owner exited |
| poll | handle; exit code or null |
| wait | handle, timeout_ms (u32; 0xffffffff infinite); exit code or null |
| wait_owner | handle; waits on actual parent and child; returns outcome and exit_code |
| kill | handle; terminate owned Job and verify empty/root exit; exit code |
| close | handle; remove ownership, terminate and verify empty/root exit; null |

Serialize calls for each handle; never attempt concurrent close while a wait is outstanding. Different Jobs retain independent process-local ownership. Close on every path, including failed creation or resume. A spawn is one-shot even when it fails. A named Job must match Local\\AgentFlowRelay_ followed by 32 lowercase hexadecimal characters; name collision fails closed. Query-only accounting is not ownership or permission to adopt a process.

After a stop request, spawn and resume are permanently denied on that handle. A verified drain is terminal and cached; repeated kill/close does not perform a second tree drain. An unverified stop cannot be cached as success, and close retains the kernel kill-on-close fallback. The host's managed wait uses bounded OS waits rather than repeated short sleep/poll calls so another host thread can request termination.

Creation uses CreateProcessW with CREATE_SUSPENDED, PROC_THREAD_ATTRIBUTE_JOB_LIST and PROC_THREAD_ATTRIBUTE_HANDLE_LIST. It pins lpApplicationName and quotes argv for the Windows CRT convention. Only duplicated standard handles are inherited. Stdout/stderr default to current standard handles; the caller must ensure they are valid and trusted. Stdin defaults to NUL; gate=true supplies one preloaded G byte for the existing batch compatibility entry, still suspended until resume. Native execution does not interpret shell syntax or launch batch files directly. If env is absent/null, inherit the current environment, as in v1. An explicit env object replaces the entire environment with a sorted double-NUL-terminated UTF-16 block; keys are nonempty ASCII without NUL or equals, case-insensitive duplicates and non-string/NUL-containing values are rejected. An empty object means an explicit empty environment. The caller must supply the existing approved environment and any required OS variables. A borrowed stdin read handle (gate=false only) is duplicated into the child; the caller owns the original handle and the pipe writer. The batch compatibility gate and explicit stdin are mutually exclusive.

The retained Job handle uses KILL_ON_JOB_CLOSE and is not inherited. Normal stop queries the Job member list, retains query/synchronize handles only after OS Job membership checks, explicitly terminates the Job, and observes zero active members, root exit and exit signals for the captured members. Snapshot races mean this is not a claim that every process ever associated with a Job was individually observed; the OS accounting remains part of the proof. Failure to observe or drain is an error, not a successful exit receipt. Abrupt owner death is handled by the existing Guardian using retained parent handle observation; abrupt Guardian death closes its Job handle. A same-session named Job query remains the existing restart evidence input, not an authorization proof. Local Job containment does not isolate malicious same-user software, network or filesystem access. No guarantees against deliberate handle duplication, privileged interference, or unsupported nested Job configuration. Actual OS failure is reported; do not infer safe completion or automatic retry.

Private host integration preserves the existing prelaunch arm receipt before resume. Mini-QA and CI use the same process library. BAT/CMD commands retain the original gated Python entry inside the native Job. Windows managed fixture workers and provider fixture subprocesses also use the native path with the original restricted environment and stdin prompt writer. Their narrow compatibility objects expose terminal exit only after successful Job drain. Other Popen adapters, POSIX, full host orchestration and credential/permission policy remain outside this crate.

## Rust integration (v0.22.0)

Use boiled_process::execute for native JSON operations or ABI v2. The public regression fixtures launch the Rust test executable itself. Earlier gated entry and Popen descriptions are historical private-host integration, not current public dependencies.

The byte-oriented process ABI rejects ambiguous duplicate JSON fields before any platform operation. The shared internal parser adds no new third-party dependency; the process input remains limited to 1 MiB.
