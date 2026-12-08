---
name: local-qa
description: Evaluate pinned declarative checks and existing JUnit/TRX reports using the native Rust evidence tool.
---
# Local QA

Build and invoke `boiled-evidence` using [the native CLI or JSON contract](../../native/evidence/README.md). Use `qa declarative` (JSON: `qa_declarative`) with a pinned rubric outside the worker workspace and exact acceptance IDs, or `qa report` (JSON: `qa_report`) with a pinned existing JUnit/TRX artifact and exact test IDs. Repeat `--required` for each CLI ID. Require a successful operation (JSON: `ok: true`), inspect every check and require zero failed checks for a local pass. Never mark skipped tests as passed. This tool does not execute tests, establish who produced a report, or provide independent product acceptance; obtain the required independent evidence separately.
