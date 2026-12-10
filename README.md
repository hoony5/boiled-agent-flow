# BOILED Agent Flow

[한국어](README.ko.md) · [Architecture](ARCHITECTURE.md) · [아키텍처](ARCHITECTURE.ko.md)

**One agent or many — the work is the same; the execution strategy is different.**

Agent count is not a measure of capability. Given equivalent model capabilities, tools, permissions, information access and sufficient execution resources, decomposable work assigned to multiple agents should also be achievable sequentially by one agent. Roles are responsibilities, not necessarily separate instances.

Use one agent by default. Add execution instances only when parallelism, context isolation, specialized resources or genuinely independent review justify their coordination and integration costs. Keep the same task dependencies, acceptance contracts and evidence requirements. Independent verification must not be replaced by a worker's self-assessment.

This is our design hypothesis, not a proven equality of quality, time, cost or reliability across arbitrary agents and workloads. Measure equivalent workloads before choosing an execution topology.


## The Agent Flow architecture

**Ballistic Plan · Recursive Grader · Role/Agent/Model separation · Evidence-first execution**

> **Design architecture:** the complete control plane described below is a design direction, not a claim that the public v0.22.0 library runs agents. The released foundation implements the independently reusable contracts and evidence tools listed in [Public scope](#public-scope-v0220).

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


## Public scope (v0.22.0)

The public native foundation includes indexed DAG dispatch, lower-copy artifact snapshots, empirical interval candidates evaluated against held-out observations, and hardened SSE terminal handling. General DAG dispatch counts distinct descendants exactly. These are provider-independent computations and verification primitives, not execution authorization or demonstrated model quality. See [full three-platform baseline](docs/native-v0220-dispatch-verification.md), [subsequent bounded-dispatch verification](docs/native-v0220-blocked-verification.md), and [compact graph and retrieval measurements](docs/native-v0220-compact-verification.md).

This is an offline, provider-independent foundation extracted from the existing Agent Flow implementation. It is not the full orchestration shell, a model runtime or an autonomous coding agent. The default offline cores do not launch models, execute worker commands, or install hooks. A separately built optional Windows process library can execute an explicitly caller-approved command; it is not an agent runtime or authorization boundary.

| Component | Purpose |
|---|---|
| `evidence: graph` | Validate task identities, dependency references and acyclicity. |
| `ballistic: trajectory` | Deterministic observation replay, conditional remaining windows and observed duration coverage. |
| `ballistic: capacity` | Fixed-lane scheduling under a supplied worker capacity. |
| `ballistic: calibration` | Training/holdout interval adjustment and coverage. |
| `evidence: fencing` | Cooperative, single-host dispatch generation and stale actor checks; the host owns atomic claims and authentication. |
| `evidence: artifact` | Read a bounded artifact and return its byte count and SHA-256 receipt. |
| `evidence: qa` | Compare actual files with a pinned, separately held declarative rubric. |
| `evidence: reports` | Parse pinned JUnit/TRX reports and require the exact acceptance case IDs. |
| `evidence: paired` | Compare matched trials with pinned evidence; report outcomes, latency and reported usage/cost. Unknown observations remain unknown. |
| `evidence: store / retrieval` | Index approved Markdown sources locally with SQLite FTS5 and return source-linked passages with byte/line evidence. |
| Native skill ranking | Batch ranking over host-supplied candidate, owner and technology vocabulary. |
| Native progress projection | Numeric objectives, readiness, AC completion and evidence waypoint rollups. |
| Native owned I/O | Bounded reads, checked pending publication, journal rotation/append and process-held writer locks. |
| Native JSON and provider policy | Strict JSON, legacy canonical bytes, direct segment replay, reservation and usage checks. |
| Native provider response and attempts | Host-supplied response metadata, advisory extraction, cost estimation and attempt guards. |
| Native SSE and round receipts | Incremental borrowed-line stream parsing, redacted operational metadata, usage and cost batches. |
| Optional native HTTP/SSE transport | Fixed-origin Responses and Batch routes, verified TLS, fused SSE or bounded streaming reads, no redirects or application-level retry. |
| Optional native Windows process control | Suspended process creation, atomic Job membership, owned lifecycle, owner identity and exit observation. |

## Installation

The public v0.22.0 source tree contains no Python implementation, adapter, test, example or packaging manifest. Build with Cargo, Rust 1.89+ (all crates), and the platform C toolchain for bundled native dependencies. OpenSSL CLI is required only for ephemeral TLS tests. No interpreter is required at runtime.

~~~sh
cargo build --release --locked --manifest-path native/ballistic/Cargo.toml
cargo build --release --locked --manifest-path native/evidence/Cargo.toml
cargo build --release --locked --manifest-path native/transport/Cargo.toml
cargo build --release --locked --manifest-path native/process/Cargo.toml
~~~

For repeated builds of all crates, the optional `--target-dir target` argument can be appended to each command (run from the repository root). Cargo can reuse compatible compiled dependencies shared by Evidence and Transport; differing features or lock resolution may still trigger recompilation. Read the resulting executables and libraries from `target/release`. The default separate target directories, lockfiles and offline/network boundaries remain unchanged.

### Native CLI

Run the built binaries from the repository root (append .exe on Windows). The named commands replace the former console scripts. JSON stdin remains supported. Create the database parent directory first.

~~~sh
native/evidence/target/release/boiled-evidence --help
native/evidence/target/release/boiled-evidence rag build --db local-output/index.sqlite3 --root skills --source skills/ballistic/SKILL.md
native/evidence/target/release/boiled-evidence rag build-v2 --db local-output/index-v2.sqlite3 --root skills --source skills/ballistic/SKILL.md
native/evidence/target/release/boiled-evidence rag search --db local-output/index.sqlite3 --root skills --query "Ballistic execution"
native/evidence/target/release/boiled-evidence rag verify --db local-output/index.sqlite3 --root skills
native/evidence/target/release/boiled-evidence qa counts --report report.xml --format junit
native/evidence/target/release/boiled-evidence artifact --run local-run --relative result.bin
native/evidence/target/release/boiled-evidence fixture --out local-fixture
native/evidence/target/release/boiled-evidence compare --suite local-fixture/suite.json --suite-sha256 EXPECTED_SHA256
~~~

`rag build` remains the v1 default. `rag build-v2` creates a separate external-content index using integer rowids; both support search, info and verify. Cross-format overwrite is rejected. See [v2 compatibility and measurements](docs/native-v0220-rag-v2-verification.md).

Obtain the expected suite SHA-256 from a trusted receipt, not an untrusted replacement. Fixture evaluation is synthetic and local.

For pinned local QA and byte-exact artifact export, see the [native CLI commands](native/evidence/README.md#named-native-commands-v0220). QA counts alone are not acceptance evidence; inspect the failed checks in a pinned evaluation.

### Native contracts and verification

- [Ballistic](native/ballistic/README.md): graph windows, replay, scheduling, remaining capacity, calibration.
- [Evidence](native/evidence/README.md): graph validation, receipts, QA, journals, provider policy, SQLite retrieval.
- [Transport](native/transport/README.md): owned Rust streaming, scoped HTTP and TLS authority.
- [Process](native/process/README.md): Windows owned Job lifecycle; other platforms reject unsupported operations.

~~~sh
cargo test --release --locked --manifest-path native/ballistic/Cargo.toml
cargo test --release --locked --manifest-path native/evidence/Cargo.toml
cargo test --release --locked --manifest-path native/transport/Cargo.toml
cargo test --release --locked --manifest-path native/process/Cargo.toml
~~~

Native CPU execution examples (not model comparisons):

~~~sh
cargo run --release --locked --manifest-path native/ballistic/Cargo.toml --example workload
cargo run --release --locked --manifest-path native/ballistic/Cargo.toml --example workload -- --ranked
~~~

See [migration verification](docs/native-v0220-verification.md) and [full three-platform baseline](docs/native-v0220-dispatch-verification.md), [subsequent bounded-dispatch verification](docs/native-v0220-blocked-verification.md), and [compact graph and retrieval measurements](docs/native-v0220-compact-verification.md). Removal of Python imports and console scripts is an intentional source-API break. Earlier implementations and measurements remain at [v0.21.0](https://github.com/hoony5/boiled-agent-flow/tree/v0.21.0). The private host is outside this migration. See [historical integration records](ARCHITECTURE.md#native-evidence-and-qa-v060) and [changelog](CHANGELOG.md) for earlier stages; they do not define current runtime dependencies.

## License

[MIT](LICENSE) · BOILED / hoony5. Third-party rights remain applicable.
