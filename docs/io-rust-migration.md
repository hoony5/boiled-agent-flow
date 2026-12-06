# Native owned I/O and lock migration (v0.10.0)

The normal host file read, checked pending publication, journal append/rotation and OS writer lock use the shared Rust evidence library. The existing host keeps strict JSON parsing, legacy canonical byte creation, nonce/time, transaction orchestration and recovery. The earlier Python lock test adapters are retained for compatibility/interoperability verification, not selected by the normal writer entry point.

## Verified on Windows x64

- Native Evidence contract tests: 29 passed; public Python regression: 117 passed; private targeted regression: 155 passed (34 ownership/lock/reconciliation, 41 journal/retention/backup, 80 host/relay/metric tests).
- 30 generated state publications, including Unicode, floats and large integers, matched the previous host byte-for-byte.
- 40 appended events and all eight resulting journal parts matched the previous host byte-for-byte.
- 1,200 fixture events across three segments replayed to identical state, sequence and digest.
- Cross-process native-to-native and legacy-to-native locks passed the existing tests. An additional native-to-legacy test confirmed an old Python lock contender is blocked until the native writer releases.
- Drift, hardlinks, missing/oversized records, pending collisions, rotation limits and simulated journal-ahead crash recovery are covered by the native and targeted host regressions.

## Local timing

Windows x64, identical 1,200-event local fixture, two warmups and five sequential samples per implementation. Previous host median 77.7419 ms; native I/O host median 76.4167 ms; latency change -1.70%. The sample ranges overlap substantially; no statistically established speedup is claimed. This is a comparison with the v0.9.0 host, not the original pre-Rust reader. Raw samples: [io-rust-measurement.json](io-rust-measurement.json). No provider calls. Peak memory, power-loss durability, other OS/filesystems and an adversarial concurrent writer are unverified.

The caller must still serialize cooperating writers, enforce path permission and apply existing crash recovery. Native I/O does not imply independent acceptance or an authenticated event.
