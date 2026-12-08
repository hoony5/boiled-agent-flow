# Frozen paired evaluation

Use `boiled-evidence fixture --out local-output` to generate a complete inspectable `agent-flow-local-paired-scorecard.v2` example. Every report, input, rubric, and output in the fixture is an actual local file. All observations are synthetic.

For an empirical comparison, prepare the same inputs and acceptance case IDs for both arms, freeze the environment and rubric, and use different workspaces and reports for each trial. The two historical arm identifiers are `direct` and `agent_flow`; use them consistently to represent your two execution strategies. The comparator does not execute the strategies.

The suite records `version`, `model_id`, `provenance`, pinned `environment` and `rubric` files, `cases`, `repetitions` and `trials`. Each case has a pinned input and expected test IDs. Each trial binds `case`, `repeat`, `arm`, `workspace`, a pinned `output`, a pinned JUnit or TRX `report`, and optional `usage`. Usage may contain operator-reported duration, model calls, input/output tokens and cost. Unknown values are null, never assumed to be zero. Refer to the generated fixture for the exact JSON schema and valid examples.

Store the manifest digest before comparison. Use the immutable input/rubric/report digests and a trusted external record of that manifest digest; a new digest computed after modification is not an independent check. The comparator reports complete pair coverage, both/direct-only/Agent-Flow-only/neither outcomes, test concordance, and paired p50/p95 and usage aggregates where available. Do not infer statistical significance or model equivalence from the synthetic fixture.
