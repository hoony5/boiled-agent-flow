---
name: evidence-rag
description: Retrieve source-pinned Markdown evidence using the native Rust SQLite FTS5 tool, without model calls.
---
# Evidence RAG

Build and invoke the `boiled-evidence` executable using [the native JSON contract](../../native/evidence/README.md). Use `rag_build` for a derived index over explicitly authorized roots and SHA-pinned documents, `rag_search` for bounded retrieval, and `rag_verify` to validate source freshness. Rebuild when a source hash changes. Cite only verified passages, with their source path, byte/line offsets and SHA. Retrieval is evidence, not an assertion that a task passed. Do not send source text or derived indexes to external services without permission.

For a host-selected candidate batch use the v0.9.0 skill_rank operation with explicit owner, weak-term, technology and phase policy. It returns ranked candidate indices without granting source access, semantic applicability or execution permission. Keep source verification and independent review in the host.
