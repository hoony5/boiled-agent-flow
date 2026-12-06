# Native provider result, cost and attempt migration (v0.12.0)

## Scope and verification

Response and artifact-scope checks, Batch advisory extraction, failure codes, cost estimation and attempt guards now use Rust. The host retains streaming, HTTP, credentials, original JSON argument parsing and typed artifact serialization, secure writes, reservation/attempt journal mutations and approval. No raw model execution, external API request or tariff table is added to the reusable library.

Windows x64, previous private v0.11.0 host baseline:
- 1,600 cost/usage receipts: all matched Decimal-based results, including cache splits, invalid and unknown counts, and unknown models.
- 196 response checks, 144 advisory checks, 430 attempt checks and 36 error classifications: all matched the previous implementation on generated valid/invalid fixtures (2,406 cases including cost).
- 65 MiB of single-call content (68,157,440 bytes) was successfully validated in memory without copying it across the ABI; this is not a disk-write or peak-memory benchmark.
- Intentional hardening: duplicate/nonfinite JSON arguments are rejected before the stage write; failure-log reads use the existing native owned-file guard. A low-effort echo and approved model/tool remain required where applicable.
- Native Evidence tests: 41; public Python regression: 117; private targeted regression: 334 (71 response/SSE, 111 budget/executor, 60 Batch, 92 host/relay), all passed.

## Local cost-estimation timing

Same 400 synthetic usage observations per sample, two warmups, seven alternating-order samples, including Python-to-Rust JSON ABI transport. Previous median 12.255 microseconds per call; Rust-backed host median 41.918 microseconds per call. This is a slowdown of 3.42x (about 29.66 extra microseconds). Migration preserves arithmetic and consolidates the contract; it does not prove faster estimation. Batch or typed transport is a separate optimization target. [Raw samples](provider-rust-measurement.json).

The measurements are local, not system-wide performance or real model accuracy. Peak memory, other OSes and real-provider execution were not measured. No paid model call was made. No new Rust dependency crates.
