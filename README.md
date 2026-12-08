# BOILED Agent Flow

[한국어](README.ko.md) · [Architecture](ARCHITECTURE.md) · [아키텍처](ARCHITECTURE.ko.md)

**One agent or many — the work is the same; the execution strategy is different.**

Agent count is not a measure of capability. Given equivalent model capabilities, tools, permissions, information access and sufficient execution resources, decomposable work assigned to multiple agents should also be achievable sequentially by one agent. Roles are responsibilities, not necessarily separate instances.

Use one agent by default. Add execution instances only when parallelism, context isolation, specialized resources or genuinely independent review justify their coordination and integration costs. Keep the same task dependencies, acceptance contracts and evidence requirements. Independent verification must not be replaced by a worker's self-assessment.

This is our design hypothesis, not a proven equality of quality, time, cost or reliability across arbitrary agents and workloads. Measure equivalent workloads before choosing an execution topology.


## The Agent Flow architecture

**Ballistic Plan · Recursive Grader · Role/Agent/Model separation · Evidence-first execution**

> **Design architecture:** the complete control plane described below is a design direction, not a claim that the public v0.21.0 library runs agents. The released foundation implements the independently reusable contracts and evidence tools listed in [Public scope](#public-scope-v0210).

### Ballistic — decide the mission before execution

Ballistic is our term for the **versioned, top-level mission contract**. The Director reasons backward from the user's goal, compares feasible alternatives and failure paths, and fixes the success criteria, scope, dependencies, ownership, constraints and expected evidence before delegation.

Ballistic freezes **what must be achieved**, not every implementation step. Managers and workers independently refine their assigned work, choose methods and recover from failures within that contract. A new fact that invalidates the goal, scope, acceptance criteria or shared constraints must be escalated to the Director for an explicit plan revision. Earlier plans and evidence remain attributable to their original version.


### Predictable trajectories — inspired by physics engines

In a physics simulation, a projectile's trajectory follows from its initial conditions and a motion law. Agent Flow applies the same design principle to work: **predict the execution trajectory, observe the real state, and correct deviations through explicit rules.** Ballistic is intended to be a state-based, discrete-event control model, not merely a static task list.

| Physics-engine concept | Agent Flow counterpart |
|---|---|
| Initial conditions | Versioned plan, source snapshot, verified state and available resources |
| Target | Final acceptance criteria |
| Trajectory | Dependency-constrained task states, conditional time windows and resource usage |
| Collision | Conflicting reads/writes, incompatible contracts or prohibited transitions |
| Observation and correction | Evidence-backed events, updated forecasts, rework or authorized replanning |

The controller should be deterministic given the same plan, initial state and ordered recorded events. Model answers, actual durations and external effects are observations, not deterministic physical laws. Unknown duration or impact must remain unknown; no fabricated ETA, probability or progress.

[Trajectory model and verification](ARCHITECTURE.md#predictable-execution-trajectory) explains the intended model and its limits. The public release includes a deterministic offline trajectory projector. A host supplies verified observations and a clock; it does not include a physical simulator or live agent runtime.


### Role ≠ Agent ≠ Model

| Design element | Responsibility |
|---|---|
| Director | Owns the mission-level Ballistic decision and final acceptance. |
| Supervisor / Grader | Refines delegated work, grades direct reports, manages rework and hands verified results upward. The same supervisor pattern repeats at each responsibility level. |
| Worker | Produces artifacts, executes the assigned work and submits evidence. |
| Agent | A variable execution instance that may perform one or several logical roles. |
| Model | An inference engine selected for the task, not a fixed organizational rank. |

The organizational ownership tree and the task dependency DAG are separate. A role can own many tasks; an agent can perform several roles sequentially, or multiple agents can execute independent tasks. **Neither the number of roles nor the number of tasks dictates the number of agents.**

### Evidence-driven control loop

The following diagram represents the **target orchestration architecture**:

```mermaid
flowchart TD
    G["User goal"] --> D["Director: decide"]
    D --> B["Ballistic Plan: versioned contract"]
    B --> S["Supervisor: refine and delegate"]
    S --> W["Worker: execute"]
    W --> E["Artifacts and evidence"]
    E --> Q["Grader: verify against acceptance criteria"]
    T["Independent tests / QA"] --> Q
    Q -->|PASS| A["Verified handoff / final acceptance"]
    Q -->|REWORK| W
    Q -->|BLOCKED| H["Hold"]
    Q -->|ESCALATE| D
```

A submission is not a pass. A Grader's local pass is not automatically mission completion. Independent tests, source evidence and the correct plan/assignment version must support acceptance. A worker's self-review, even under a different role, is not independent verification.

### One contract, variable execution topology

```text
Same Ballistic Plan + task DAG + acceptance criteria

Single agent  : Director → Supervisor → Worker → Grader
Multiple agents: Director → Supervisors → independent Workers → Graders

Same goal, permissions and verification. Different scheduling.
```

Start with one execution instance. Increase concurrency only when independent work is ready, ownership/write boundaries are safe and measured gains justify context transfer, coordination and integration costs. Use evidence-backed paired evaluation rather than agent count as a proxy for intelligence or quality.

See the [architecture](ARCHITECTURE.md#target-control-plane-ballistic) for the design contracts and the distinction between intended orchestration and released primitives.


## Public scope (v0.21.0)

v0.21.0 adds exact dispatch fast paths for unique-path DAGs, lower-copy artifact snapshots, empirical interval candidates evaluated against held-out observations, and hardened SSE terminal handling. General DAG dispatch still counts distinct descendants exactly. These are provider-independent computations and verification primitives, not execution authorization or demonstrated model quality. See [release verification and measurement](docs/native-v0210-verification.md).

This is an offline, provider-independent foundation extracted from the existing Agent Flow implementation. It is not the full orchestration shell, a model runtime or an autonomous coding agent. The default offline cores do not launch models, execute worker commands, or install hooks. A separately built optional Windows process library can execute an explicitly caller-approved command; it is not an agent runtime or authorization boundary.

| Component | Purpose |
|---|---|
| `agent_flow_core.dependency_graph` | Validate task identities, dependency references and acyclicity. |
| `agent_flow_core.ballistic_trajectory` | Deterministic observation replay, conditional remaining windows and observed duration coverage. |
| `agent_flow_core.ballistic_capacity` | Fixed-lane scheduling under a supplied worker capacity. |
| `agent_flow_core.ballistic_calibration` | Training/holdout interval adjustment and coverage. |
| `agent_flow_core.queue_relay_fencing` | Cooperative, single-host dispatch generation and stale actor checks; the host owns atomic claims and authentication. |
| `agent_flow_core.run_artifact` | Read a bounded artifact and return its byte count and SHA-256 receipt. |
| `agent_flow_core.local_declarative_qa` | Compare actual files with a pinned, separately held declarative rubric. |
| `agent_flow_core.local_test_report_qa` | Parse pinned JUnit/TRX reports and require the exact acceptance case IDs. |
| `agent_flow_core.local_paired_scorecard` | Compare matched trials with pinned evidence; report outcomes, latency and reported usage/cost. Unknown observations remain unknown. |
| `evidence_rag` | Index approved Markdown sources locally with SQLite FTS5 and return source-linked passages with byte/line evidence. |
| Native skill ranking | Batch ranking over host-supplied candidate, owner and technology vocabulary. |
| Native progress projection | Numeric objectives, readiness, AC completion and evidence waypoint rollups. |
| Native owned I/O | Bounded reads, checked pending publication, journal rotation/append and process-held writer locks. |
| Native JSON and provider policy | Strict JSON, legacy canonical bytes, direct segment replay, reservation and usage checks. |
| Native provider response and attempts | Host-supplied response metadata, advisory extraction, cost estimation and attempt guards. |
| Native SSE and round receipts | Incremental borrowed-line stream parsing, redacted operational metadata, usage and cost batches. |
| Optional native HTTP/SSE transport | Fixed-origin Responses and Batch routes, verified TLS, fused SSE or bounded streaming reads, no redirects or application-level retry. |
| Optional native Windows process control | Suspended process creation, atomic Job membership, owned lifecycle, owner identity and exit observation. |

## Installation

v0.20.0 extends the optional Windows process library with explicit environment blocks, stdin handles and verified member exit. Rebuild the process DLL for ABI 2 before using the updated host. The existing offline and transport dependency locks are unchanged. Their standalone CLIs require no Python or provider key. Evidence RAG bundles SQLite FTS5. Build with locked Cargo dependencies (Rust 1.89+ for evidence):

```sh
git clone https://github.com/hoony5/boiled-agent-flow.git
cd boiled-agent-flow
cargo build --release --locked --manifest-path native/ballistic/Cargo.toml
cargo build --release --locked --manifest-path native/evidence/Cargo.toml
# Required for transport users and the complete Python test suite:
cargo build --release --locked --manifest-path native/transport/Cargo.toml
# Windows process users and complete Windows regression suite:
cargo build --release --locked --manifest-path native/process/Cargo.toml
```

See [Ballistic](skills/ballistic/SKILL.md), [Evidence RAG](skills/evidence-rag/SKILL.md), [Local QA](skills/local-qa/SKILL.md), [Paired evaluation](skills/paired-evaluation/SKILL.md), and the [Ballistic JSON API](native/ballistic/README.md) / [Evidence JSON API](native/evidence/README.md). [Evidence migration results](docs/evidence-rust-migration.md).

For existing host compatibility APIs use Python 3.11+ (SQLite FTS5 for legacy SQL adapters). Native adapters load the compiled libraries without falling back to the replaced Python algorithms. Host-specific SQL, callbacks, general Python object serialization/deserialization, raw event iteration, recovery, execution authority and other provider transports remain in the host. The optional native transport handles approved Responses, Batch/file operations, and separate read-only authority requests; it does not authenticate identities or authorize provider calls. Verified journal replay and owned JSON validation now run in Rust. Install from the checkout after building:

```sh
python -m pip install -e .
```

### Reproducible comparison fixture

The native CLI can evaluate a pinned v1/v2 suite or generate the synthetic fixture without Python. See [native operations](native/evidence/README.md) and [paired migration measurements](docs/paired-rust-migration.md). The compatibility commands below also call Rust.

```sh
agent-flow-fixture --out local-output
```

This creates a new directory of synthetic inputs, output files, a rubric and JUnit reports, and evaluates four matched trial pairs. It never calls a model. The historical `direct` and `agent_flow` arm names are comparison labels, not agent counts. To test one vs. many agents, run both strategies under equivalent conditions and record actual evidence for each arm. The fixture's outcomes and usage are synthetic, not a performance benchmark.

To compare your own frozen manifest:

```sh
agent-flow-compare --suite local-output/suite.json --suite-sha256 <sha256>
```

The expected SHA must come from the previously frozen manifest, not be recomputed after tampering. See [evaluation contract](docs/EVALUATION.md) for the manifest and evidence requirements.

### Task dependency validation

```python
from agent_flow_core.dependency_graph import validate_dependencies

validate_dependencies({
    "plan": {"depends_on": []},
    "implement": {"depends_on": ["plan"]},
    "verify": {"depends_on": ["implement"]},
})
```

### Evidence retrieval

```python
from pathlib import Path
from evidence_rag import EvidenceIndex, sha

docs = Path("docs").resolve()
source = docs / "EVALUATION.md"
index = EvidenceIndex("local-index.sqlite3", allowed_roots=[docs])
index.rebuild([{
    "name": "evaluation",
    "path": str(source),
    "sha256": sha(source.read_bytes()),
}])
for hit in index.search("evidence verification", budget_bytes=8000)["hits"]:
    print(hit["source_path"], hit["start_line"], hit["content_sha256"])
```

This retrieves source evidence, not an AI-generated answer. Apply the host's authorization before using retrieved data. The index is derived data; no database file or private source corpus is shipped.

## Executable trajectory example

Integer milliseconds; the host supplies validated status observations. Immediate activation/dispatch and declared first-start-to-acceptance durations are assumptions, not guaranteed ETAs.

~~~python
from agent_flow_core.ballistic_trajectory import Bounds, Task, Replay, project

tasks = {"a": Task(Bounds(2000, 3000)),
         "b": Task(Bounds(3000, 5000)),
         "join": Task(Bounds(1000, 2000), ("a", "b"))}
replay = Replay(tasks)
ready = {"status": "ready", "attempts": 0, "enabled": True}
replay.consume(1, 0, {tid: ready for tid in tasks})
print(project(tasks, replay)["conditional_remaining_ms"])
# {'lower': 4000, 'upper': 7000}
print(project(tasks, replay, serialization_edges=(("a", "b"),))["conditional_remaining_ms"])
# {'lower': 6000, 'upper': 10000}
replay.consume(2, 0, {"a": {"status": "running", "attempts": 1, "enabled": True}})
print(project(tasks, replay, as_of_ms=3000)["conditional_remaining_ms"])
# upper is None: the observed running task reached its declared upper bound.
~~~

The host still owns authenticated journals, fencing, and collision control. A hold, review wait, or interrupted attempt has an unknown upper duration. Coverage is descriptive over comparable completed first attempts, not calibrated confidence.

## Resource-bounded trajectory and calibration

`ballistic_capacity.schedule(tasks, max_workers, serialization_edges=...)` compares deterministic topological, critical-tail and serial-fallback lane plans. A lane is a sequential reservation; fixed dependency and conflict-serialization edges are never removed. Conditional windows account for these lane edges, not unlimited concurrency. The selected candidate minimizes the finite upper bound among the compared heuristics (then lower bound); global optimality is not proven. Holds and unknown durations stay unbounded. The host must provide all other resource/permission constraints and perform actual dispatch separately.

```python
from agent_flow_core.ballistic_capacity import compare
result = compare(tasks, 2)  # tasks from the trajectory example
print(result["serial"]["selected"]["window_ms"])
print(result["scaled"]["selected"]["window_ms"])
```

`ballistic_calibration.fit(training, holdout, cohort=...)` widens declared intervals only by residuals observed in the training set. It rejects conflicting duplicate samples, mixed cohorts, and reused Run/source identities across partitions. At least two distinct training Run IDs and one held-out sample are required. Held-out coverage, out-of-range error, and correction are reported separately; neither statistical independence nor confidence is inferred. Use comparable workloads, environment, timing basis and provider policy. The host validates source evidence; no automatic plan change occurs.

The [local CPU fixture](examples/ballistic_workload.py) executes the same deterministic work under one and four worker lanes with an output oracle independent of the schedule. It uses a pilot, three training trials, and three holdout trials per arm. See [measured fixture results](docs/ballistic-workload-measurement.md). It is not a live LLM benchmark.



## Bounded optimality and mid-flight correction (v0.8.0)

`ballistic_capacity.optimize(tasks, max_workers, node_budget=20000)` augments the heuristic lane schedule with a bounded exact search. The objective is the makespan at the declared upper durations, with homogeneous non-preemptive worker lanes and fixed precedence/conflict edges. The lower bound is the maximum of the critical path and total work divided by capacity (rounded up). A matching bound or exhaustive search certifies optimality for that model; a node-budget cutoff reports the remaining lower/upper objective gap. At most nine tasks are enumerated and the node budget is capped at 50,000. Unknown durations never yield a finite optimality claim.

```python
from agent_flow_core.ballistic_capacity import optimize
from agent_flow_core.ballistic_remaining import remaining
plan = optimize(tasks, 2)
print(plan["optimization"])
# With the verified observations replay from the trajectory example:
current = remaining(tasks, replay, 2)
print(current["status"], current["selected"])
```

`remaining` removes host-verified completed tasks, reserves a distinct lane for every recorded running task, and recomputes the pending windows from the same observed projection. An assumed capacity below the running count, unresolved paused/blocked/submitted/rework status, or an active task conflicting with the frozen graph blocks a finite-lane recommendation. This is read-only planning, not a process probe or live reassignment. The host supplies accurate occupancy and any additional resource constraints.

`ballistic_calibration.fit_ranked(..., target_per_mille=900)` uses one maximum residual per distinct training Run ID and order statistic ceil((n+1)*target/1000). A 900 target needs at least nine distinct training IDs; if the rank is unsupported or there is no holdout, no finite correction is returned. It reports held-out coverage, outside error, and total interval width. Exchangeability and future coverage are not established by this code.

See the [interleaved CPU fixture](examples/ballistic_ranked_workload.py) and [actual measurement](docs/ballistic-ranked-measurement.md) for 12 training and eight held-out trials per arm. This is not a live-model comparison.



## Verification

```sh
cargo test --locked --manifest-path native/ballistic/Cargo.toml
cargo test --release --locked --manifest-path native/evidence/Cargo.toml
python -B -m unittest discover -s tests -v
```

See [security boundaries](SECURITY.md). The local tests and synthetic benchmark do not establish real-model E2E parity or independent product certification.

## License

[MIT](LICENSE) · BOILED / hoony5. Third-party rights remain applicable.

## Native execution contracts

[Runtime contracts skill](skills/runtime-contracts/SKILL.md) covers DAG validation, cooperative fencing, byte-pinned journal verification/folding, and pure lifecycle transitions. These primitives do not authorize execution, write the journal, acquire a host lock or approve a task. See [migration and measurements](docs/runtime-rust-migration.md).

## Native skill ranking and progress projection

The native evidence CLI accepts the host-parameterized skill_rank and progress operations. It never loads an internal job catalog or infers authorization. The private host keeps candidate acquisition, source admission, role routing, independent QA and actual execution. See [the API](native/evidence/README.md) and [migration evidence](docs/projection-rust-migration.md).

## Native journal storage and writer locks

The native library retains file identity and ownership checks, byte-preserving publication, the existing journal format and the host recovery protocol. OS locks are held by the same ABI process, not a standalone CLI invocation. The caller authorizes paths and side effects and holds the lock across the complete transaction. [API](native/evidence/README.md) ? [Migration evidence](docs/io-rust-migration.md).

## Native JSON and provider policy

The native evidence crate validates owned JSON and replays complete bounded journal segments using the legacy canonical-byte contract. Provider guards take the host-approved provider catalog and verified reservations; they do not invoke a provider or grant execution authority. See [API](native/evidence/README.md) and [differential validation and measurements](docs/json-policy-rust-migration.md).

## Native provider response and attempt guards

Provider-result checks and decimal cost estimation are reusable offline operations. The host supplies the approved model, tool, path and tariff and owns actual authorization, secure artifact writes, streaming, credential handling, and transport. Large artifact content is not duplicated across the ABI just to validate its scope. See [API](native/evidence/README.md) and [migration measurements](docs/provider-rust-migration.md).

## Native SSE and round receipts

The caller supplies stream bytes and clock observations synchronously. Rust parses frames and summarizes operations without retaining raw deltas in the summary, and returns the final response for host-side validation. Round usage and cost aggregation share one native path; historical cost receipts can be processed in bounded batches. Actual HTTP transport, credentials, execution authority and product acceptance remain host-owned. [API](native/evidence/README.md) ? [Migration measurements](docs/sse-round-rust-migration.md).

## Optional native HTTP/SSE transport

See [transport API and trust boundaries](native/transport/README.md) and [local migration measurements](docs/http-rust-migration.md). The network crate is not linked into the offline evidence or Ballistic libraries. Its production entry point performs an actual HTTPS request only when explicitly invoked by an authorized caller. The fixture entry point is restricted to loopback and a dummy credential. No model execution or billing is required to run the tests.

## Native streaming provider routes (v0.15.0)

The optional network crate now also exposes scoped streaming HTTP response handles for Batch upload/create/retrieve/cancel/download/probe and stored-response recovery. The private host uses these for Batch, Responses probes, smoke checks and Astra/Solo. The caller retains approval, credential sourcing, error-body handling, file bounds, early response-ID observations and GET-only recovery policy. [Contract](native/transport/README.md) | [Validation](docs/http-stream-rust-migration.md).

## Additional native Responses routes (v0.16.0)

The fixed-origin Rust HTTP layer also handles input-token counting and the existing contract/review/build/shared-memory/five-layer Responses request adapters. Host-side payload policy, quota checks, response validation and error classification remain unchanged. Administrative invoice and online authentication endpoints are intentionally excluded: their authority and URL contracts require separate verification. [Validation](docs/remaining-http-rust-migration.md).

## Native authority transport and scheduling guards (v0.17.0)

The optional transport exposes separate read-only admin and AuthServer entry points, not additional general Responses routes. Admin GET requests are scoped to the fixed OpenAI origin and exact path/query vocabulary. AuthServer requests require a caller-supplied trusted URL pin and verified TLS, or explicitly enabled loopback HTTP with a nonzero port. The host retains real authority, session/tenant matching and exact Decimal cost aggregation. Native delegation dependency partitioning and verification-phase scheduling guards preserve external evidence and deferred acceptance boundaries. [Validation](docs/authority-schedule-rust-migration.md).

## Native dispatch and worker observation (v0.18.0)

The evidence kernel calculates exact distinct descendant priority and actor occupancy, evaluates the existing host-supplied retry/upgrade model ladder, and combines worker log diagnostics, observed usage and byte-exact SHA. Large raw logs use a synchronous borrowed-byte ABI instead of JSON re-encoding. Actual worker spawning, process-tree ownership, termination proof, authorization, journal mutations and independent acceptance remain host-owned. [Migration evidence and measurements](docs/orchestration-rust-migration.md).

## Optional Windows process lifecycle (v0.19.0)

The separate native process library creates a suspended executable with Windows Job membership at creation, restricted standard-handle inheritance and explicit resume. The private host uses it for Relay Guardian and mini-QA/CI containment. Existing authorization, cost reservation, durable prelaunch arm receipt, restart policy and independent acceptance remain host-owned. No PID adoption or new live model route is added. BAT/CMD compatibility uses the existing Python gated entry inside the Job. POSIX and other worker process adapters remain in the host. [API](native/process/README.md) | [Local validation and timing](docs/process-rust-migration.md).

## Native managed worker lifecycle (v0.20.0)

Windows managed fixture workers and provider fixture subprocesses now use the native Job process library. Host-supplied restricted environment variables and raw prompt bytes are retained; normal exit and explicit stop drain the Job, confirm root exit, and wait for member handles captured before termination. The process ABI is now 2: old DLLs are rejected rather than silently ignoring the new environment/stdin fields. General Popen compatibility, POSIX and actual model execution authority remain outside this change. [Validation and local timings](docs/native-worker-rust-migration.md).
