---
name: runtime-contracts
description: Validate task dependencies, cooperative fencing, hash-linked journal batches and basic lifecycle actions using the native Rust evidence CLI.
---
# Runtime contracts

Build the native executable using [the JSON API](../../native/evidence/README.md). Use dependency_validate before scheduling. Preserve host-owned claim nonces, canonical ticket bytes and generation when using fence_new_body, fence_seal, fence_validate or fence_is_current. A claim hash is not authentication and a native check does not acquire a worker lock.

Use journal_verify and journal_fold only with the original canonical event body and pinned digest. Verify contiguous sequence and previous hash; reject corruption, gaps and malformed snapshots. Apply the returned snapshot or delta inside the existing authorized host protocol; never rewrite historical hashes. Use task_transition for the seven basic lifecycle actions. Supply verified host readiness and interlock facts. Do not use the result as authorization, actual execution, independent QA or final acceptance.

No models, network or arbitrary commands are invoked by the native kernel.

Use task_readiness, metric_project/metrics_project, mission_progress and milestone_rollup for read-only projections of host-verified inputs. Do not substitute rounded progress, a metric pass or a readiness result for an actual authorization or independently verified product acceptance.

For approved storage transactions use the v0.10.0 owned I/O and journal file operations. Preserve the existing canonical bytes, hold a process-lifetime OS writer lock for the complete transaction, and retain pending data for recovery. Never assume a standalone CLI call retains a lock after it exits. Do not use these primitives as authorization or an OS isolation sandbox.

Use v0.11.0 json_canonical for bounded legacy canonical bytes and journal_fold_segment for an owned, verified segment. Preserve all historical digests; native parse/guard success does not grant execution authority. Supply approved provider names and independently verified reservations to provider/session/reserved-call guards. Use cache_usage_summary only for observed usage, not actual billed cost.

Use v0.12.0 provider result, artifact scope, advisory, cost and attempt operations only with actual host-derived facts and a verified attempt projection. Keep model transport, credentials, secure writes, review and journal authority in the host. Null usage/limits retain their documented meanings; an estimate is never a paid invoice or an execution authorization.

Use v0.13.0 SSE and round receipt operations for local stream replay and accounting only. Preserve the actual transport clock, the host error boundary, unknown usage and cost provenance. Stream output is untrusted evidence, not authority. Do not retain raw deltas or hidden reasoning in operational summaries.

The optional v0.14.0 native transport performs one explicit network-capable Responses POST. Use it only after host authority and budget checks. Never retry automatically on ambiguous outcome, bypass required proxy/CA settings, or accept a provider response without the existing independent host checks. See [transport contract](../../native/transport/README.md).

The v0.15.0 raw streaming transport supports only the listed fixed-origin Batch/file and stored Responses routes. Use explicit host authorization, preserve byte/size contracts, close each handle, observe response IDs before completion, and recover by GET only. Never resend an uncertain POST. See [transport ABI](../../native/transport/README.md).

The v0.16.0 native transport also supports the fixed Responses input-token count route. Never interpret a count as invoice verification. Do not route organization Costs or external AuthServer through the generic Responses client; their trust contracts differ.

Use the v0.17.0 read-only authority entry points only with the correct host-approved credential and trusted AuthServer URL pin. Keep session/tenant and invoice rules in their existing owners; never interpret an admin aggregate as per-call billing. Native dependency partition and phase guards retain external evidence and deferred AC obligations.

Use v0.18.0 dispatch_priority/dispatch_occupancy and adaptive_route only as projections of verified host inputs. Preserve resource and Ballistic gates, actual authorization, receipt provenance and manager grade. Use worker_log_diagnose or the borrowed log ABI on owned bytes; retain missing usage and pending-review states. Actual OS process ownership, termination and independent QA remain with the host.

The optional v0.19.0 Windows process library is explicitly execution-capable. Invoke it only from the existing approved host command path. Keep durable reservation and arm before resume, process-local handle ownership, output/timeout limits, and independent exit/recovery proof. Close each owned Job. Never adopt a persisted PID or treat containment as authorization or acceptance.

For v0.20.0 Windows managed fixture workers, build native/process for ABI 2. Keep the existing explicit restricted environment and prompt pipe, and require verified owned Job drain before recording process exit. Do not substitute a PID-based stop or uncontained fallback for a native failure. Preserve the existing approval, receipt and independent QA contract; actual model CLI execution remains disabled.
