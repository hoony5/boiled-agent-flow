# BOILED Agent Flow

[한국어](README.ko.md) · [Architecture](ARCHITECTURE.md) · [아키텍처](ARCHITECTURE.ko.md)

**One agent or many — the work is the same; the execution strategy is different.**

Agent count is not a measure of capability. Given equivalent model capabilities, tools, permissions, information access and sufficient execution resources, decomposable work assigned to multiple agents should also be achievable sequentially by one agent. Roles are responsibilities, not necessarily separate instances.

Use one agent by default. Add execution instances only when parallelism, context isolation, specialized resources or genuinely independent review justify their coordination and integration costs. Keep the same task dependencies, acceptance contracts and evidence requirements. Independent verification must not be replaced by a worker's self-assessment.

This is our design hypothesis, not a proven equality of quality, time, cost or reliability across arbitrary agents and workloads. Measure equivalent workloads before choosing an execution topology.

## Public scope (v0.1.0)

This is an offline, provider-independent foundation extracted from the existing Agent Flow implementation. It is not the full orchestration shell, a model runtime or an autonomous coding agent. It does not launch models, execute worker commands, or install hooks.

| Component | Purpose |
|---|---|
| `agent_flow_core.dependency_graph` | Validate task identities, dependency references and acyclicity. |
| `agent_flow_core.queue_relay_fencing` | Cooperative, single-host dispatch generation and stale actor checks; the host owns atomic claims and authentication. |
| `agent_flow_core.run_artifact` | Read a bounded artifact and return its byte count and SHA-256 receipt. |
| `agent_flow_core.local_declarative_qa` | Compare actual files with a pinned, separately held declarative rubric. |
| `agent_flow_core.local_test_report_qa` | Parse pinned JUnit/TRX reports and require the exact acceptance case IDs. |
| `agent_flow_core.local_paired_scorecard` | Compare matched trials with pinned evidence; report outcomes, latency and reported usage/cost. Unknown observations remain unknown. |
| `evidence_rag` | Index approved Markdown sources locally with SQLite FTS5 and return source-linked passages with byte/line evidence. |

## Installation

Python 3.11+; Evidence RAG requires a Python SQLite build with FTS5. No third-party runtime packages or API keys are required. Install locally from GitHub; no package-registry release is implied.

```sh
git clone https://github.com/hoony5/boiled-agent-flow.git
cd boiled-agent-flow
python -m pip install .
```

### Reproducible comparison fixture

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

## Verification

```sh
python -B -m unittest discover -s tests -v
```

See [security boundaries](SECURITY.md). The local tests and synthetic benchmark do not establish real-model E2E parity or independent product certification.

## License

[MIT](LICENSE) · BOILED / hoony5. Third-party rights remain applicable.
