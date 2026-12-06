# Architecture

[한국어](ARCHITECTURE.ko.md) · [README](README.md)

## Dependency boundaries

```text
Host: model execution, scheduling, authentication, permissions, atomic state
     | supplies approved task definitions and evidence
     v
Agent Flow Core                  Evidence RAG
  dependency_graph                 approved Markdown -> derived FTS index
  queue_relay_fencing              -> source-verified passages
  run_artifact
  declarative QA / test report QA
  paired scorecard -> frozen comparison
     | returns results / evidence
     v
Host: independent acceptance and any authorized side effects
```

Neither package imports the other. The core shares small canonical-hash, identifier, read-path and XML parsing primitives. Evidence RAG owns its own source parsing, index format and retrieval contracts. Both operate independently of a model provider. This release includes no queue store, scheduler, host runner, or production authorization mechanism.

## Contracts

- Task edges must refer to valid known tasks, never the task itself; cycles and duplicate edges are rejected. The graph validator does not schedule work or establish completion.
- Dispatch identity includes a generation and claim ID. A host must serialize assignment publication and validate its current assignment before accepting a result. The digest is an integrity check, not a secret or authentication proof.
- Artifact receipt contains relative path, bytes and SHA-256. Read checks reject traversal, linked paths and invalid sizes; this is not process isolation.
- Declarative QA checks declared existence or UTF-8 text predicates against a pinned rubric, not arbitrary program behavior. External test reports must contain the expected case IDs. Report bytes and hashes do not prove who actually ran the tests.
- Frozen comparisons pair identical case/repetition identities. Missing pairs and unknown usage are represented as such. A passing local rubric is not independent product certification.
- Evidence RAG indexes explicitly supplied Markdown; original source bytes remain canonical. Retrieval rechecks source and passage integrity. Host code owns source permissions, deletion/retention and answer generation.

## Evaluation of the philosophy

Treat single-agent and multi-agent execution as two arms of an experiment, not as different definitions of success. Freeze goal, accessible inputs, tools, permissions, model settings and acceptance cases; vary execution strategy, record actual cost and latency, and compare matched outcomes. The included synthetic fixture tests the comparison machinery, not the hypothesis itself.
