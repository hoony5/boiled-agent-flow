# Paired evaluation Rust migration (v0.7.0)

The pinned v1/v2 evaluator, paired distributions, synthetic fixture generation and bounded artifact receipts/read now use the existing Evidence Rust crate. Compatibility Python calls retain the host contracts; there is no Python calculation fallback. No new crates were added.

## Verified results

- Baseline: public v0.6.0 commit 2c442abb862619450753e2dd033f2836d09dd647.
- 40 generated v1 suites and 16 v2 variants: complete result equality with the previous Python comparator, including missing pairs and unknown metrics.
- 21 synthetic fixture files: exact byte equality across old/new generators.
- Four artifact fixtures (empty, small text, binary, 1 MB): exact receipt and byte equality.
- Direct native JSON CLI matched the host compatibility API.
- Native contract tests: 12 passed, including non-index overwrite refusal and hardlink rejection. Public regression 117 passed; private targeted regression 92 passed on the pre-version-bump source.
- Existing v1 schema remains unchanged. Corrupt/non-index destinations are not overwritten.

## Local measurement

Same frozen fixture (eight trials/four pairs), 3 warmups, five sequential samples of five comparisons each; Windows x64, includes local disk I/O, native QA and ABI transport. Old median 68.45706 ms, Rust median 36.88048 ms, ratio 1.856x. No LLM calls. These local timings do not establish actual agent performance, system-wide speedup, memory reduction or cross-platform results.

Raw samples: [paired-rust-measurement.json](paired-rust-measurement.json).

The direct compatibility helper compare_frozen now requires a matching SHA-pinned suite.json; compare accepts arbitrary manifest filenames. Host authorization, actual test execution, job-specific SQL/callbacks, and independent final acceptance are not migrated by this change.
