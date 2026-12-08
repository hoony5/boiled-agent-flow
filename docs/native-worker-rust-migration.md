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
