# v0.21.0 native verification and measurement

## Verification scope

All four native crates were rebuilt in release mode with locked dependencies on Windows, Linux (offline Docker), and macOS ARM64. Python regression tests used the respective rebuilt libraries. Process lifecycle operations remain Windows-only; non-Windows builds do not imply native process lifecycle support. No live provider calls were made.

| Suite | Windows | Linux | macOS ARM64 |
|---|---:|---:|---:|
| Ballistic Rust | 17 | 17 | 17 |
| Evidence Rust | 68 | 68 | 68 |
| Transport Rust | 5 | 5 | 5 |
| Process Rust | 6 | 0 | 0 |
| Python passed | 169 | 159 | 159 |
| Python platform skips | 1 | 11 | 11 |
| Failures | 0 | 0 | 0 |

Property tests exercise an independent transitive-closure oracle, including unique-predecessor and unique-successor graphs. The sparse fallback has a 17,000-node shared-descendant regression. Windows and macOS property suites used `PROPTEST_CASES=1024`; Linux used default settings. Three isolated source mutations (missing transitive contribution, missing direct-child bit, and duplicate shared descendant) each compiled and were killed by an assertion failure. This is targeted mutation evidence, not a repository-wide mutation score.

## Local performance comparison

Baseline: `8483b6740b3761ae16b9df2889ad5f396c585d43`. Windows 11, Python 3.14.7, separate baseline and candidate native release binaries and their corresponding Python bridges. Each case uses three warmups and 15 measured calls per build. Order alternates between cases. Peak process working set includes Python, native libraries, and input data; it is not a native allocation measurement. All six baseline/candidate result SHA-256 digests matched.

| Scenario | Baseline p50 (ms) | Candidate p50 (ms) | Baseline/candidate | Peak working set before/after (MiB) |
|---|---:|---:|---:|---:|
| Chain, 12,000 nodes | 110.82 | 78.35 | 1.41x | 61.54 / 45.31 |
| Forest, 12,000 nodes | 110.20 | 83.91 | 1.31x | 60.76 / 45.32 |
| Joined DAG, 1,500 nodes | 7.54 | 12.08 | 0.62x | 27.88 / 27.78 |
| Schedule, 800 tasks | 37.66 | 32.59 | 1.16x | 30.31 / 30.27 |
| Fit, 5,000 observations | 72.31 | 71.78 | 1.01x | 37.23 / 37.45 |
| Artifact snapshot, 8 MB | 18.03 | 11.76 | 1.53x | 39.42 / 39.50 |

The joined-DAG case was slower in the first run. Four additional alternating-order pairs (60 measured calls per build) produced pooled p50 values of 10.87 ms before and 11.52 ms after, a roughly 6% regression. Individual baseline rounds varied substantially. The optimization is retained for the unique-path workloads, while the general joined-DAG result is explicitly recorded as a regression risk rather than a speedup. This local test does not establish a universal performance bound, a zero-regression guarantee, or native-only peak allocation savings.

The combined four DLL sizes were 13,025,792 bytes before and 13,038,080 bytes after (+12,288 bytes, approximately +0.094%). No claim of binary size reduction is made. Runtime dependencies and ABI versions are unchanged by this optimization pass.

Raw measurements: [six scenarios](native-v0210-measurement.json), [joined-DAG recheck](native-v0210-joined-recheck.json).

## Historical reproduction (v0.21.0)

Check out [v0.21.0](https://github.com/hoony5/boiled-agent-flow/tree/v0.21.0) first. These historical commands do not apply to the Rust-only public v0.22.0 source tree.

Build both source revisions in release mode. Prepare the baseline directory with its `src/` and the four release native libraries at its root. From the candidate repository, run:

```sh
python examples/native_comparison.py --baseline /path/to/baseline --out measurement.json
```

Run `cargo test --locked --release --manifest-path native/<crate>/Cargo.toml` and `cargo build --locked --release --manifest-path native/<crate>/Cargo.toml` for `ballistic`, `evidence`, `transport`, and `process`. Run `python -m unittest discover -s tests -q` with the repository `src/` on `PYTHONPATH`. Set `PROPTEST_CASES=1024` for the extended property run.

## Boundaries

Python CLI and host-facing compatibility interfaces are deliberately preserved. Only the measured native computational and transfer paths were changed; a wholesale language rewrite was not warranted. Linux Rust 1.100 emits existing `AtomicU64::fetch_update` deprecation warnings; retaining the calls preserves the declared older compiler compatibility. The release verifies local/offline behavior, not real-provider latency, service throughput, or non-Windows process containment.
