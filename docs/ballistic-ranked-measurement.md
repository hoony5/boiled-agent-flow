# Interleaved Ballistic CPU measurement - 2026-12-06

Actual local deterministic workload; no model calls. Windows AMD64, Python 3.14.7, 24 logical CPUs. Same four independent PBKDF2 tasks and join hash as the v0.3.0 fixture. One pilot per arm; subsequent arms alternate order, with 12 training and eight holdout trials per arm. Output oracle matched all trials.

| Measure | 1 lane | Up to 4 lanes |
|---|---:|---:|
| Median wall ms (20 trials) | 259.0 | 83.0 |
| Pilot forecast ms | 209 | 74 |
| Holdout baseline coverage | 0/8 | 0/8 |
| Holdout adjusted coverage | 6/8 | 8/8 |
| Holdout outside distance before / after (ms) | 589 / 30 | 98 / 0 |
| Mean adjusted holdout interval width (ms) | 178.0 | 74.0 |
| Symmetric expansion ms | 89 | 37 |

The nominal target rank is 900 per mille; n=12, rank=12. One-lane holdout misses two samples. Four-lane holdout covers eight, not proof of 90% future coverage. Expansion increases interval width, so coverage alone is not accuracy. Arms share one non-exclusive machine and no exchangeability or generalizable speedup is established. Pilot estimates omit executor overhead, wall measurements include it.

Raw evidence: [ballistic-ranked-measurement.json](ballistic-ranked-measurement.json). Reproduce with the archived [v0.21.0 workload](https://github.com/hoony5/boiled-agent-flow/blob/v0.21.0/examples/ballistic_ranked_workload.py) after installing the package.
