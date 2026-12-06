"""Compatibility adapter for the native iterative dependency validator."""
from .evidence_native import native
from .contracts import FlowError


def validate_dependencies(tasks):
    if not isinstance(tasks, dict):
        raise FlowError("invalid_task_graph")
    if any(not isinstance(tid, str) for tid in tasks):
        raise FlowError("invalid_identifier:task_id")
    return native("dependency_validate", tasks=tasks)
