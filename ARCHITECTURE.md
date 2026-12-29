# Architecture

> Historical integration descriptions refer to earlier releases and the separate private host. Current public source is Rust-native.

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


### Predictable execution trajectory

**Target design — physics-inspired discrete-event control, not deterministic LLM inference.**

In projectile motion, the predicted path follows from initial conditions and a motion law. In Agent Flow, the trajectory is a sequence of work states constrained by a versioned contract. Use a discrete-event model because completion and evidence arrive as events, not as continuous position in physical space.

#### State and transition law

Let P be the frozen Ballistic revision, S the state (verified task statuses, dependency readiness, resource ownership, evidence IDs and observed resource consumption), and e an ordered observed event. The intended controller is:

```text
S[0]     = initial_state(P, source_snapshot, resource_snapshot)
S[k + 1] = transition(P, S[k], e[k])
trajectory = replay(P, S[0], recorded_events)
```

The same initial state, plan and ordered event bytes must reproduce the same state under the same reducer version. Record actual time, generated identifiers, model results, test results and external outcomes as event inputs; do not read hidden clocks or random values inside the reducer. A different LLM answer is a different observation, not a violation of deterministic replay. This does not guarantee the same artifact from the same natural-language request.

#### Forecast and collision

For a fixed acyclic dependency graph (including chosen serialization edges), a fixed as-soon-as-possible dispatch policy, and declared nonnegative duration intervals, propagate conditional completion intervals:

```text
start_lo[i] = max(end_lo[p] for predecessors p; default 0)
start_hi[i] = max(end_hi[p] for predecessors p; default 0)
end_lo[i]   = start_lo[i] + duration_lo[i]
end_hi[i]   = start_hi[i] + duration_hi[i]
```

An unknown upper bound propagates as unknown. Finite forecast intervals are conditional on the declared durations, resource assumptions, failure branches and dispatch policy; they are not guaranteed completion times. Resource capacity, queueing, retries and integration delays require explicit modelling or observations. For example, two independent tasks with durations [2,3] and [3,5], followed by a task with duration [1,2], have a conditional critical-path completion interval [4,7]. If their writes conflict and the first two must be serialized, it becomes [6,10]. These are illustrative time units, not measured execution times.

Collision candidates arise when unordered tasks may overlap in time and a write set intersects the other task's read/write set, or when declared contract versions disagree. Uncertain effects are not proof of independence. Hold or serialize affected work; a forecast is never an authorization grant. Capacity limits and caller-authorized hard budgets are enforced separately from forecasts.

#### Observation, correction and acceptance

Forecasts and actual observations remain distinct. Update the remaining trajectory after an observed task result, a verified milestone, a resource change or a failure. Local deviations can trigger a contract-defined rework or rescheduling path. Changes to the goal, shared acceptance criteria or authority require an explicitly authorized new Ballistic revision. Preserve prior forecasts and observations rather than editing their history.

Completion is an evidence-backed terminal predicate, not elapsed time, estimated percentage or the model's confidence. A waypoint is a verified state transition, not an arbitrary position on a progress bar.

For code changes, run strict lint on the changed component and its affected dependency paths. Prefer property-based checks for essential domain invariants, state transitions, retries and cancellation, using independent expected behavior rather than implementation snapshots. Preserve existing functions and required boundaries. Reuse valid evidence; expand checks only on affected contracts or observed failures. Compare the local task with its frozen parent goal and scope, domain contracts, and unnecessary abstraction or redundant state; the host still owns authorization, independent product QA, and final acceptance. These are verification rules, not additional model passes or a claim that this library executes them.

**Target verification:** deterministic replay and event-order semantics; rejection of stale assignment evidence; no conflicting uncoordinated writes; propagation of unknown bounds; no unverified terminal acceptance; and out-of-sample calibration of predicted intervals against observed runs. Report coverage, forecast error and sample conditions before claiming predictability. A synthetic fixture does not establish empirical performance or an exact real-world ETA.

The public v0.21.0 foundation includes the pure trajectory projector, descriptive interval coverage, and a training-only empirical interval candidate evaluated on held-out observations. A host supplies the validated event stream, clock and serialization edges. Automatic plan revision, collision discovery, actual scheduling and agent execution remain outside the public runtime.


### Resource and observation calibration (v0.5.0)

The released `ballistic_capacity` computes fixed sequential lane reservations under a specified worker capacity, preserving caller-supplied conflict edges. It selects among three deterministic candidates and leaves dispatch, actual resource admission, and runtime scheduling to the host. This is an initial full-plan forecast, not an estimate of an already-running worker allocation.

The released `ballistic_calibration` separates training and holdout Run identities, preserves unknown bounds, and reports conservative residual expansion and held-out error. The reported coverage is descriptive; it does not establish a probabilistic ETA, statistical independence, or live-model performance. A correction is advisory and cannot revise a frozen plan.



### Bounded exact search and observed reservations (v0.5.0)

The optional optimizer minimizes the conditional upper-duration makespan of homogeneous sequential lanes. All feasible acyclic lane sequences can be constructed by choosing a ready task and its lane. The search prunes only prefixes that cannot beat the incumbent, collapses identical lane availability, and uses an explicit deterministic node budget. A proof is limited to this mathematical model, not actual runtime. Remaining-capacity planning removes verified tasks and seeds reserved lanes from recorded running tasks before scheduling the rest; unresolved occupancy blocks the recommendation.

Ranked calibration uses disjoint Run identities, one maximal residual per training Run, and an order statistic with a sample-count gate. Report interval width as well as holdout error. A statistical interpretation would require exchangeability of comparable runs and a fixed pre-calibration predictor; neither is inferred. The frozen plan and dispatch permission remain unchanged.



### Native Rust kernel (v0.5.0)

Replay, DAG windows, scheduling, exact search, remaining capacity and calibration use one Rust implementation. The direct CLI has no Python dependency. The public Rust API, JSON CLI and C ABI use that implementation directly; the former Python adapters were removed in v0.22.0. The host owns event authentication and execution authority; the native evidence kernel now verifies and folds hash-linked journal batches. See [migration evidence](docs/ballistic-rust-migration.md).


### Control and failure paths

1. **Decide:** the Director fixes the mission-level contract, including exclusions, quantitative acceptance where applicable, dependency edges and known failure branches. Do not require a new strategy decision for routine execution.
2. **Refine:** each Supervisor derives actionable subtasks inside its scope. The ownership tree does not erase cross-team DAG dependencies.
3. **Execute:** the host allocates ready work to the smallest suitable set of execution instances. Overlapping writes, missing prerequisites and resource constraints must be resolved before parallel dispatch.
4. **Grade:** collect actual artifact and test evidence. A Supervisor returns PASS, REWORK, BLOCKED or ESCALATE for its own scope; independent QA is a separate evidence source.
5. **Rework or revise:** a failed local criterion returns to the worker under the same plan; a change to the top-level goal, shared acceptance criteria, scope or authority requires a Director-approved new revision. Do not rewrite prior evidence.
6. **Accept:** only verified results are eligible for upward handoff; mission completion requires the final integrated acceptance criteria. Host code owns authorization and atomic transitions.

### Design versus the released v0.21.0 foundation

Dispatch uses reverse topological counting when every vertex has at most one predecessor or every vertex has at most one successor. The reachable sets counted along outgoing edges are then disjoint. General DAGs retain exact bounded bitset union or sparse marked traversal; a diamond's shared descendant is counted once. The fast path's traversal is O(V+E), excluding identifier lookup and deterministic priority sorting. Snapshot reads retain file identity, receipt, byte-limit and strict-JSON checks while reserving ABI prefix space in the original buffer.

| Concept | Included public primitive | Outside this release |
|---|---|---|
| Ballistic / dependency contract | DAG validation, observation replay and conditional remaining windows | Full plan authoring, trusted journal storage and live orchestration |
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

> Historical integration milestones (v0.6.0–v0.20.0). These records describe the original host integration at each version, not current public dependencies. Since v0.22.0 the public checkout is Rust-only; see [current verification](docs/native-v0220-dispatch-verification.md). Private host integration remains separate.

## Native evidence and QA (v0.6.0)

The standalone CLI and ABI v1 share one Rust implementation for Markdown evidence, SQLite FTS5, source verification, declarative QA and JUnit/TRX results. The host still owns source authorization, trusted pins, independent acceptance, and orchestration. The native checker does not execute tests or infer product acceptance. See [the native contract](native/evidence/README.md) and [migration evidence](docs/evidence-rust-migration.md).

## Native paired evaluation and artifacts (v0.7.0)

The native evaluator validates pinned v1/v2 manifests, exact case pairs, actual files and reports, and aggregates paired-only latency/usage and outcome counts. The fixture generator emits reproducible synthetic files; no agents or tests are executed. Artifact receipts and exact-byte reads use the native file-identity guard. Missing usage remains null; a local pass is never independent product acceptance. Host authorization and atomic execution remain outside the library. See [migration evidence](docs/paired-rust-migration.md).

## Native runtime contracts (v0.8.0)

The native evidence crate validates an iterative task DAG and cooperative fencing identities, verifies the existing canonical event bytes and folds bounded journal batches, and evaluates seven basic Task lifecycle actions. The host supplies original canonical JSON, nonce, readiness, authorization and managed-worker interlock facts. Journal batching retains legacy snapshots and deltas, original digest values and exact large integers. At most 128 events and 8 MB of canonical event bytes are folded per batch. Durable append, rotation, file locking, state reconciliation, observation callbacks, actual work admission, submission and approval remain host responsibilities. See [migration evidence](docs/runtime-rust-migration.md).

## Native skill ranking and progress projection (v0.9.0)

The native evidence crate batches lexical relevance and ranking using caller-supplied candidate facts and owner/technology policy, without loading the private job catalog. It also projects counter/gauge/ratio objectives, readiness, exact acceptance completion and descendant evidence milestones from host-verified facts. Display rounding cannot declare an incomplete mission COMPLETE. The host remains responsible for source verification, policy, actual side effects, authenticated evidence and independent acceptance. See [migration evidence](docs/projection-rust-migration.md).

## Native owned I/O and writer locks (v0.10.0)

The evidence crate provides bounded owned-file reads, identity-checked create and pending-file publication, journal segment inventory/rotation and durable append, and process-held OS writer locks. ABI lock handles retain actual OS file locks in the calling process. File bytes, canonical serialization and the original journal hashes remain compatible with the previous host. The host still owns strict JSON parsing, canonical bytes, authorization, transaction order, state recovery, and execution. This is cooperative local file protection, not an adversarial filesystem sandbox or a power-loss durability proof. See [migration evidence](docs/io-rust-migration.md).

## Native JSON and provider policy (v0.11.0)

The verified journal reader now reads, strictly parses, canonicalizes, verifies and folds one bounded segment in Rust, returning only its projection and optional ordered observations. The legacy Unicode, sorted-key and finite binary64 byte contract is preserved in the tested compatibility domain; older journal digests are not rewritten. Owned JSON is validated natively before the Python compatibility API constructs its original-order object. General host-object serialization and raw-event iteration remain Python. Generic provider policy validates explicitly supplied limits, approved-provider vocabulary, claim reservations and weighted usage. The host still owns trusted reservation provenance, route/credential policy, cost tariffs, actual provider transport and authority. See [migration evidence](docs/json-policy-rust-migration.md).

## Native provider response, cost and attempts (v0.12.0)

The native evidence library validates completed/model-compatible responses, one permitted function call, exact artifact scope, Batch advisory output and bounded redacted failure classification. The compatibility host retains JSON argument decoding, canonical object encoding, secure writes, SSE and HTTP transport. It sends only content shape/path facts, not unbounded artifact content, to the scope validator. Decimal rate estimates use supplied rates, integer fixed-point arithmetic and nearest-even rounding; estimates are not invoices. Native attempt guards check readiness, fresh attempt identities, pending review and optional resource ceilings. The host retains authenticated reservations, journal mutation, model selection and actual authority. See [migration evidence](docs/provider-rust-migration.md).

## Native SSE and usage batches (v0.13.0)

Rust incrementally parses borrowed lines supplied by a synchronous host callback, checks sequence duplicates and terminal events, and projects count/byte/timing metadata. The final response is returned for host validation; intermediate raw deltas are not stored in the summary. The host retains HTTP transport, time measurement and credentials. Native per-round receipts aggregate nonnegative integer usage, exact cost estimates, cache coverage and stream counts. Cost batches preserve ordering and unknown values; historical feature reporting uses batches of up to 128 receipt requests. No provider transport or approval is introduced. See [migration evidence](docs/sse-round-rust-migration.md).

## Native HTTP/SSE fusion (v0.14.0)

A separate optional native transport library combines fixed-origin HTTPS Responses POST and the existing SSE parser. The offline evidence dependency graph is unchanged. The caller supplies exact authorized body bytes and a credential, and owns cost reservation, permissions, artifact validation and recovery. The transport does not follow redirects or implement application-level retries. Standard public WebPKI roots are used. The managed host rejects required proxies and explicit custom CA overrides instead of silently bypassing them. Other provider paths remain host-owned. See [migration evidence](docs/http-rust-migration.md).

## Native scoped streaming HTTP (v0.15.0)

Alongside the fused SSE entry point, the optional network library exposes fixed-route HTTP response handles. The caller supplies approved request bytes and credentials; Rust validates the method/path/header subset, opens the response once, and reads directly into caller-provided bounded buffers. Handles are process-local and explicitly closed. The private compatibility layer keeps existing Batch file bounds, response metadata, early Astra/Solo response-ID observation, and retrieval-only recovery. No new dependency versions, provider calls, general URL capability, authentication or acceptance authority are introduced. Auxiliary token counting, authentication, invoice and diagnostic HTTP routes remain outside this migration. See [validation](docs/http-stream-rust-migration.md).

## Additional scoped Responses HTTP (v0.16.0)

The native transport allowlist now admits POST /v1/responses/input_tokens. Six auxiliary Responses host adapters reuse the same fixed-origin, TLS-verified, no-redirect native HTTP reader. Authorization, reservation, payload shape and response interpretation remain in Python. Organization Costs and external AuthServer routes are explicitly excluded because their trust boundaries differ. No generic URL routing is introduced.

## Separate read-only authority transport and schedule guards (v0.17.0)

Admin Costs/project GETs and AuthServer validation use distinct native entry points; ordinary model requests cannot reach them. The native admin path validates fixed-origin routes and query vocabulary. The AuthServer adapter validates the trusted caller pin, scheme and exact session-validation path, and sends no-store with no proxy or redirect. Loopback HTTP requires explicit permission and port. The actual server remains responsible for JWT/session/membership authority, while the host retains identity matching and Decimal monetary arithmetic. Native graph guards partition delegation dependencies without removing external evidence and prevent immediate verification tasks from depending on deferred verification. Neither transport nor schedule guards confer execution or acceptance authority. See [validation](docs/authority-schedule-rust-migration.md).

## Native dispatch and process observation (v0.18.0)

The native priority operation preserves distinct-descendant count and lexical tie breaking. Reverse topological bitset unions compute the dense transitive closure within a 32 MiB bitset allocation budget; sparse iterative traversal preserves the same exact ordering for larger graphs. Occupancy reserves unknown active owners rather than assuming free slots. Generic adaptive routes take the host policy catalog and observed failure cause, not a hardcoded private provider catalog. The worker log reader combines byte-exact hash, best-effort JSONL diagnostics and observed usage over a borrowed raw byte span. Unknown or invalid usage does not become a verified zero. A completed process remains pending review. The existing host retains log ownership and configured limits, OS process handles and process-tree termination, verified receipts, resource contracts, permissions, journal writes and independent acceptance. See [validation](docs/orchestration-rust-migration.md).

## Native Windows Job lifecycle (v0.19.0)

A separate opt-in process library creates suspended Win32 processes with Job membership at creation and an explicit standard handle allowlist. The Relay Guardian verifies its actual parent and creation identity, then retains the existing host reservation and durable arm-before-resume protocol. Stop uses only the owned Job and verifies zero active members and root exit. The non-inherited Job handle retains the kernel kill-on-last-close boundary. BAT/CMD compatibility uses the existing gated entry inside the Job. This is local lifecycle containment, not an OS security sandbox, credential boundary, or independent acceptance. Other Popen and POSIX paths remain in the host. See [validation](docs/process-rust-migration.md).

## Native managed worker lifecycle (v0.20.0)

The Windows managed worker and provider fixture adapter retain the host-scoped environment and input pipe, but create a suspended member of a native owned Job. The host keeps its original approval and prompt writer. Terminal state is exposed only after native close/stop verifies zero active Job members, root exit and exit signals for verified member handles captured before termination. This strengthens observation, not filesystem/network isolation or arbitrary process adoption. The ABI version changes to 2 because older DLLs would not enforce explicit environment and stdin fields. Other process adapters, POSIX, host orchestration, model policy and acceptance remain in Python.
