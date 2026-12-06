# Architecture

[한국어](ARCHITECTURE.ko.md) · [README](README.md)


## Target control plane: Ballistic

This section describes the intended orchestration contract. The public library is the evidence and validation foundation, not the runtime enforcing the complete contract.

| Boundary | Intended invariant |
|---|---|
| Ballistic Plan | An immutable revision binds the objective, scope, ownership, shared task dependencies, acceptance criteria, allowed branches, resources and constraints. |
| Director | Resolves ambiguity, compares alternatives and defines falsifiable success criteria; authorizes changes to the top-level contract. |
| Recursive Supervisor / Grader | Refines the delegated scope and grades direct reports. Local sequencing, implementation choices and rework remain autonomous within the parent contract. |
| Worker | Owns concrete execution and artifact production within its delegated boundary; may not approve its own output as independent QA. |
| Execution topology | Role, task, agent and model are independent dimensions. A single execution instance can switch roles; independent work can be assigned to many. |
| Acceptance | Submission, local grade and final acceptance are distinct. Each decision references its plan revision, task, assignment and evidence. |

### Control and failure paths

1. **Decide:** the Director fixes the mission-level contract, including exclusions, quantitative acceptance where applicable, dependency edges and known failure branches. Do not require a new strategy decision for routine execution.
2. **Refine:** each Supervisor derives actionable subtasks inside its scope. The ownership tree does not erase cross-team DAG dependencies.
3. **Execute:** the host allocates ready work to the smallest suitable set of execution instances. Overlapping writes, missing prerequisites and resource constraints must be resolved before parallel dispatch.
4. **Grade:** collect actual artifact and test evidence. A Supervisor returns PASS, REWORK, BLOCKED or ESCALATE for its own scope; independent QA is a separate evidence source.
5. **Rework or revise:** a failed local criterion returns to the worker under the same plan; a change to the top-level goal, shared acceptance criteria, scope or authority requires a Director-approved new revision. Do not rewrite prior evidence.
6. **Accept:** only verified results are eligible for upward handoff; mission completion requires the final integrated acceptance criteria. Host code owns authorization and atomic transitions.

### Design versus the released v0.1.0 foundation

| Concept | Included public primitive | Outside this release |
|---|---|---|
| Ballistic / dependency contract | Task ID, dependency and cycle validator | Plan authoring, version persistence, branch selection and Director orchestration |
| Execution topology | Cooperative claim/generation fencing checks | Scheduler, atomic claim store, actual agents and provider execution |
| Recursive Grader | Pinned declarative QA and JUnit/TRX case validation | Manager hierarchy, automatic grading and rework execution |
| Evidence ledger | Bounded artifact receipts and source-verified retrieval | Durable orchestration journal, authenticated evidence and production acceptance |
| Strategy measurement | Matched-trial comparison and a synthetic reproducibility fixture | Live single/multi-agent experiment and empirical performance claims |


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
