"""Fenced, per-dispatch actor identity for cooperative single-host Relay workers.

Actor nonce is an ownership identifier, not an authentication secret. Only the
trusted process supervisor may make actual liveness/termination assertions.
"""
from __future__ import annotations

import uuid

from .contracts import FlowError, canonical, sha


def matches_claim(row, ticket):
    return (row.get("task_id") == ticket["task"]
            and row.get("claim_id") == ticket["claim_id"]
            and row.get("generation") == ticket["generation"])


def has_fenced_assignment(row):
    queue = row.get("stage_queue") or {}
    return (row.get("status") == "running" and queue.get("status") == "claimed"
            and queue.get("relay_fenced") is True
            and isinstance(queue.get("relay_assignment"), dict))


def new_assignment(queue, task, slot, inbox, definition):
    generation = queue.get("relay_generation", 0) + 1
    nonce = uuid.uuid4().hex
    data = _ticket_data(queue, task, slot, inbox, definition, generation, nonce)
    queue["relay_generation"] = generation
    return {**data, "ticket": sha(canonical(data))}


def _ticket_data(queue, task, slot, inbox, definition, generation, nonce):
    return {"task": task, "actor": slot + "-" + nonce[:16], "slot": slot,
            "claim_id": nonce, "generation": generation, "inbox": inbox,
            "job_id": queue["job_id"], "position": queue["position"],
            "definition_sha256": definition}


def validate(queue, ticket):
    if queue.get("relay_fenced") is not True:
        return
    generation = queue.get("relay_generation")
    if type(generation) is not int or generation < 0:
        raise FlowError("relay_fence_generation_invalid")
    _validate_exit(queue, ticket)
    if ticket is None:
        return
    _validate_ticket(queue, ticket, generation)


def _validate_ticket(queue, ticket, generation):
    if ticket.get("generation") != generation:
        raise FlowError("relay_fence_generation_mismatch")
    if not _identity_ok(ticket, ticket.get("claim_id"), ticket.get("slot")):
        raise FlowError("relay_fence_identity_invalid")
    _hash_matches(ticket)


def _hash_matches(ticket):
    base = {key: value for key, value in ticket.items() if key != "ticket"}
    if sha(canonical(base)) != ticket.get("ticket"):
        raise FlowError("relay_fence_ticket_integrity_invalid")


def _identity_ok(ticket, claim, slot):
    return (isinstance(claim, str) and len(claim) == 32 and
            all(c in "0123456789abcdef" for c in claim) and
            isinstance(slot, str) and ticket.get("actor") == slot + "-" + claim[:16])


def is_current(queue, ticket):
    current = queue.get("relay_assignment") or {}
    if not isinstance(current, dict) or not current or not _ticket_digest_valid(current):
        return False
    if not isinstance(ticket, dict):
        return False
    return ticket == current or _matches_dispatch_projection(queue, current, ticket)


def _matches_dispatch_projection(queue, current, ticket):
    """Allow only the published nonprivileged dispatch view, never extra fields."""
    fields = ("task", "actor", "ticket", "slot", "generation", "claim_id",
              "job_id", "position", "stage", "inbox_messages")
    if set(ticket) != set(fields):
        return False
    if any(ticket.get(key) != current.get(key) for key in fields[:8]):
        return False
    return _dispatch_metadata_ok(queue, current, ticket)


def _dispatch_metadata_ok(queue, current, ticket):
    stages = queue.get("stages") or []
    return (ticket["inbox_messages"] == current.get("inbox") and
            ticket["stage"] in {stage["id"] for stage in stages if "id" in stage})


def _ticket_digest_valid(ticket):
    value = ticket.get("ticket")
    if not isinstance(value, str):
        return False
    body = {key: value for key, value in ticket.items() if key != "ticket"}
    return sha(canonical(body)) == ticket["ticket"]


def require_actor(queue, actor):
    if queue and queue.get("relay_fenced"):
        current = queue.get("relay_assignment") or {}
        if actor != current.get("actor"):
            raise FlowError("relay_fence_stale_actor_ack")


def _validate_exit(queue, ticket):
    exited = queue.get("relay_exit")
    if exited is None:
        return
    if (not isinstance(exited, dict) or
            ticket is None or
            exited.get("generation") != ticket.get("generation") or
            exited.get("claim_id") != ticket.get("claim_id") or
            queue.get("status") != "blocked"):
        raise FlowError("relay_fence_unverified_quarantine_state")
