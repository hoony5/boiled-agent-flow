---
name: paired-evaluation
description: Compare frozen evidence for equivalent workloads with the native paired scorecard.
---
# Paired evaluation

Build the native `boiled-evidence` CLI once using [the JSON API](../../native/evidence/README.md). Use `paired_fixture` only to generate a new synthetic fixture, and `paired_compare` for a real SHA-pinned suite. Supply the trusted suite digest and exact case/repetition identities. For v2, preserve the input, output, rubric, environment and JUnit/TRX pins. Keep hidden acceptance rubrics outside worker workspaces.

Compare only complete pairs. Preserve unknown usage as null, and do not count a skipped or failed acceptance check as success. A disagreement between operator report and actual output checks is not accepted. Report the scope of real measurement and never treat synthetic fixture timings or local QA as independently authenticated agent performance.

Use `artifact_receipt` for bounded SHA receipts and `artifact_read` only when the exact validated bytes are required. This tool never runs agents or tests; permissions and final independent acceptance belong to the host.
