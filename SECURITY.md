# Security boundaries

This release is a local, offline library. It does not launch agents or external programs, authorize tools, or install hooks. The host is responsible for authentication, execution isolation, permissions, atomic queue transitions and acceptance.

- Use only caller-approved evidence and source roots. Do not place secrets, credentials, private run logs or a production data dump in examples or an index committed to Git.
- The path/receipt helpers and QA readers are intended for cooperative local workspaces. They are not a hardened sandbox against a concurrent adversarial writer. Isolate untrusted workers at the OS/container boundary.
- SHA-256 receipts detect changes relative to a trusted pinned digest. They are not signatures, proof of authorship, or proof of execution.
- Keep frozen inputs, rubric and expected acceptance IDs outside the worker's writable workspace. An operator report is not independently authenticated. Do not classify an incomplete or skipped test as a pass.
- A fencing nonce identifies an assignment, not an authenticated actor. The host must atomically publish and check the current claim. No distributed lease or process-liveness guarantees are provided here.
- Derived SQLite FTS data contains searchable document text. Treat the index as sensitive as the source and apply the host's retention and deletion rules.

- The native evidence CLI and ABI inherit the caller process permissions. Explicit approved source roots, a separate derived index destination, trusted source/report hashes, and authorized input paths remain mandatory host responsibilities. Native path and file-identity checks are cooperative safeguards, not a sandbox. Never load untrusted libraries, indexes or rubrics. Verified source bytes are cached only within each retrieval query.
