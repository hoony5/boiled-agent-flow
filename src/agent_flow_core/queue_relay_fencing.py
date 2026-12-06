"""Native cooperative fencing; the host supplies nonce, canonical bytes and lock."""
from __future__ import annotations

import uuid
from .contracts import canonical
from .evidence_native import native


def _body_bytes(ticket):
    if not isinstance(ticket, dict):
        return ""
    return canonical({k: v for k, v in ticket.items() if k != "ticket"}).decode("utf-8")


def _queue(queue):
    keys = ("relay_fenced", "relay_generation", "relay_assignment", "relay_exit",
            "status", "job_id", "position", "stages")
    return {key: queue[key] for key in keys if key in queue}


def matches_claim(row, ticket):
    return native("fence_matches_claim", row={k: row.get(k) for k in
                  ("task_id", "claim_id", "generation")}, ticket=ticket)


def has_fenced_assignment(row):
    return native("fence_has_assignment", row={"status": row.get("status"),
                  "stage_queue": _queue(row.get("stage_queue") or {})})


def new_assignment(queue, task, slot, inbox, definition):
    body = native("fence_new_body", queue=_queue(queue), task=task, slot=slot,
                  inbox=inbox, definition=definition, nonce=uuid.uuid4().hex)
    ticket = native("fence_seal", body=body, canonical=_body_bytes(body))
    queue["relay_generation"] = ticket["generation"]
    return ticket


def validate(queue, ticket):
    if queue.get("relay_fenced") is not True:
        return
    native("fence_validate", queue=_queue(queue), ticket=ticket,
           canonical=_body_bytes(ticket))


def is_current(queue, ticket):
    return native("fence_is_current", queue=_queue(queue), ticket=ticket,
                  canonical=_body_bytes(queue.get("relay_assignment")))


def require_actor(queue, actor):
    if queue and queue.get("relay_fenced"):
        native("fence_require_actor", queue=_queue(queue), actor=actor)
