# Local Ballistic workload measurement - 2026-12-06

Actual local CPU execution, not simulated timing or an LLM benchmark. Windows AMD64, Python 3.14.7, 24 logical CPUs. Four independent PBKDF2-HMAC-SHA256 tasks (180,000 iterations each), then one join hash. Same logical graph and direct-output oracle in both arms. The fixture reserves fixed lanes and uses a local thread pool; the executor is not an Agent Flow production worker.

| Measure | 1 worker lane | Up to 4 worker lanes |
|---|---:|---:|
| Pilot-based conditional point forecast | 203 ms | 101 ms |
| Six measured wall times (ms) | 282, 227, 197, 274, 221, 216 | 102, 107, 92, 100, 113, 79 |
| Median wall time | 224 ms | 101 ms |
| Held-out baseline coverage | 0/3 | 0/3 |
| Held-out adjusted coverage | 3/3 | 1/3 |
| Held-out total outside distance before/after | 102 -> 0 ms | 35 -> 19 ms |

The observed median ratio is approximately 2.22x for this specific workload. The first three trials per arm train the interval widening; the last three test it. The point forecast excludes executor overhead whereas measured wall time includes it. Arms ran in sequence on one machine, sample size is small, and the environment was not exclusively reserved. No confidence or generalizable speedup is claimed. The four-lane holdout result is insufficient to claim accurate forecasting. Both arms matched the expected outputs; no model/API calls were made.

Raw reproducible observation record: [ballistic-workload-measurement.json](ballistic-workload-measurement.json). Historically reproduced with `the archived [v0.21.0 workload](https://github.com/hoony5/boiled-agent-flow/blob/v0.21.0/examples/ballistic_workload.py)` after installing the package. A new run produces different actual timings.
