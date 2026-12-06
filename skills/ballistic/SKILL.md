---
name: ballistic
description: Calculate deterministic execution trajectories, compare worker capacities, and calibrate conditional duration bounds without calling models.
---

# Native Ballistic skill

Build the local Rust executable once: `cargo build --release --locked --manifest-path native/ballistic/Cargo.toml`.

Run the built `native/ballistic/target/release/boiled-ballistic` (Windows: `boiled-ballistic.exe`). Supply one UTF-8 JSON request on stdin. It returns one JSON envelope on stdout: `{"ok":true,"result":...}` or `{"ok":false,"error":...}`. Errors exit 2. No Python interpreter or provider API is needed for these commands.

Use `replay` for observed event sequences, `schedule` for initial capacity (optional `node_budget` for bounded exact optimization), `compare` for one vs. multiple lanes, `remaining` for an existing replay snapshot, and `fit` for disjoint training/holdout samples. See [native API](../../native/ballistic/README.md) for schemas.

Preserve unknown bounds as null. Use the same task contract, pinned evidence, and acceptance criteria in comparisons. The caller owns event ordering/authenticity, evidence verification, resource conflict edges, permissions and actual scheduling. Do not treat a prediction, optimization proof, or calibration as execution authorization or independent QA.
