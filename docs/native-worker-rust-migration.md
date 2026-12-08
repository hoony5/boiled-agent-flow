# Native Windows managed worker lifecycle (v0.20.0)

Windows managed fixture workers and provider fixture subprocesses now create suspended native Job members, use the same host-approved environment and prompt writer, and expose exit only after native tree drain. The process ABI changes to 2, and the Python loader refuses older DLLs to avoid silently ignoring environment or input fields. Build the process crate again before using this host. No fallback starts a Windows worker outside the native Job. The POSIX paths, legacy/general Popen adapters, host orchestration, authorization, model execution and independent review remain outside this migration.

## Regression evidence (Windows x64)

- Native process tests: 4 passed. Release build passed.
- Public Python suite: 157 passed, including real process ABI, explicit environment and stdin transfer.
- Private targeted worker/fixture and offline policy: 12 passed; supervisor/watchdog/provider/skill scope and Codex wiring: 104 passed; Guardian/restart and mini-QA containment: 25 passed.
- 302 selected test executions passed; 50 further repetitions of the original failing descendant-signal test passed. After function-size-only refactoring, the 7 native ABI and 12 worker/offline tests were rerun (not added to the total).
- An actual 1,500,000-byte prompt is transferred through the original pipe without JSON transport limits. Hash and output match; an ambient token canary does not enter the explicit worker environment.
- Initial testing detected that Job active accounting could report zero before a descendant process object was signaled. The fix retains actual synchronize/query handles for observed Job members after membership verification, terminates the owned Job, then waits for zero active accounting, root exit and observed member exit. An independent Win32 oracle checks the held descendant handle at return, not just a persisted PID. The counterexample is retained in the regression suite.
- No model API calls or live Codex execution. Private regression harness blocks production model/admin/auth transport. Existing host admission, cost, skill scope, journal and independent QA contracts remain.

## Local timing

Three warmups and 15 alternating-order measurements per arm. Same isolated local Python fixture executable, explicit environment, 1,500,000-byte prompt and hash output; all 36 executions matched. Previous v0.19.0 provider fixture Popen median 83.5078 ms; native Job-backed worker median 92.2998 ms. The new path was 10.53% slower in this workload. It performs additional containment and exit verification; the measurements do not isolate the cost of each added step. [Raw samples](native-worker-rust-measurement.json).

Process DLL: 262,144 bytes. External dependency versions and other native crate locks are unchanged. Peak memory, non-Windows behavior, unsupported Job environments and real provider performance are not measured. Job containment is not an adversarial sandbox or a guarantee of individual handle observation for every transient descendant.

## Post-release wait and drain hardening

A stop request is terminal even if drain verification fails. Only successful drain verification is cached, so a subsequent kill/close need not repeat the member checks. The managed host uses bounded 50 ms OS waits rather than 10 ms sleep/poll cycles; the bound allows the host monitor to acquire the lock and stop the process. Fixed Relay fixture actors also use owned Jobs and separate temporary output streams. Capture reads at most 16,001 bytes per stream to preserve the existing overflow checks; this is not a hard disk-write quota during execution.

Local Windows x64 comparison against the preceding ABI-2 implementation (public baseline 2fdf440): three warmups and 20 rotating-order samples per arm. A 1,500,000-byte stdin fixture produced the exact same digest in every execution. Median elapsed times were 93.2385 ms for legacy Popen, 102.4980 ms for the previous native adapter, and 99.5083 ms for the new native adapter. Native wait/poll ABI calls fell from 197 to 40 across the 20 samples. The measured create-and-kill median changed from 7.7901 to 7.3787 ms. An earlier run varied in the opposite direction for stdin latency; the small measured difference does not establish a stable speedup. The current native path remains slower than the uncontained Popen reference.

See [raw samples and DLL hashes](native-wait-drain-measurement.json). No ABI version or external dependency change, model call, or live provider execution. The timing excludes provider and model work and does not establish memory or cross-platform performance.

## Linux compatibility check (2026-12-08)

The 1821fe9 native sources were built with locked dependencies in a local Linux x64 Rust 1.100.0 container with networking disabled and the existing Cargo cache. Ballistic, Evidence and Transport passed 11, 57 and 4 Rust tests respectively. The Windows process crate also compiled on Linux; its direct ABI 2 create request returned the Windows-only error. The public Python 3.12 suite, including the added unsupported-platform guard, ran 162 cases: 151 passed and 11 Windows-only cases were skipped. Windows Python 3.14 ran the same 162 cases: 161 passed and the non-Windows guard was skipped. These results do not claim a native POSIX process implementation or macOS support verification.
