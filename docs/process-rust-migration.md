# Windows native process lifecycle (v0.19.0)

The optional Rust process library replaces Python ctypes Job creation/accounting and the ordinary EXE gated subprocess launch for the Relay Guardian and mini-QA/CI containment paths. It creates suspended members with Job membership at creation, checks actual parent identity and creation time, and resumes only on the existing host's explicit request. The host keeps the durable arm receipt, paid-session reservation, authorization and recovery. BAT/CMD compatibility keeps the original gated entry inside the native Job. Generic worker Popen adapters and POSIX remain host-owned.

## Verified on Windows x64

- Native process contract tests: 3 passed. Release build succeeded.
- Public Python suite: 156 passed, including six new real native process ABI tests.
- Private Guardian/restart/SessionHost/fleet: 56 passed, including actual owner/guardian death, descendants, named accounting, restart quarantine and manual fenced recovery.
- Private QA/CI: 80 passed; Relay/worker/executor: 84 passed. Mini process subset was rerun after adapter cleanup (six passed; not added to the total).
- Exact empty/quoted/Unicode arguments, working directory, suspended-before-resume marker, invalid handle, one-shot failure, owned tree termination and batch-file compatibility were exercised. Independent Win32 test oracle retained for process exit.
- Initial fleet harness rejected synthetic loopback authentication. Only explicitly allowed loopback sessions were permitted on rerun; all live model/admin transport remained blocked. No real provider calls or charges.

379 selected test executions passed (not a repository-wide or cross-platform certification). Original design map did not link the existing Job source; the map is updated to the existing execution, verification, security, and recovery decisions. No new planning identity or approval is created.

## Timing

Same no-model local QA command and output, three warmups per implementation and 15 alternating-order samples per implementation. Previous v0.18.0 host median 128.2328 ms; native path 88.1908 ms; 1.454x median ratio. Exact exit classification and output bytes match, and current OS identity/session match the prior implementation. The poll interval contributes to end-to-end latency; this is not a measurement of CreateProcessW alone. Raw samples: [measurement](process-rust-measurement.json).

Native DLL: 245,248 bytes, not a net memory or deployment-size saving. Existing external dependency versions, evidence/transport/Ballistic locks unchanged. The optional process lock contains 14 package identities including this crate. Windows-only behavior tested; unsupported Windows versions/nested Job settings may fail closed. Real provider execution, peak memory and other OSes are not verified. No live execution authority has changed.
