"""Validate a task dependency DAG without importing the orchestration runtime."""
from .contracts import FlowError, validate_id

def _dep_references(tasks):
    for tid, task in tasks.items():
        for dep in task["depends_on"]:
            if dep not in tasks or dep == tid:
                raise FlowError("unknown_or_self_dependency:" + tid)

def _dep_visit(tasks, marks, tid):
    if marks.get(tid) == 1:
        raise FlowError("dependency_cycle:" + tid)
    if marks.get(tid) == 2:
        return
    marks[tid] = 1
    for dep in tasks[tid]["depends_on"]:
        _dep_visit(tasks, marks, dep)
    marks[tid] = 2

def _dep_graph(tasks):
    _dep_references(tasks)
    marks = {}
    for tid in tasks:
        _dep_visit(tasks, marks, tid)

def validate_dependencies(tasks: dict) -> None:
    """Validate task IDs, dependency lists, missing edges and cycles; return None."""
    if not isinstance(tasks, dict):
        raise FlowError("invalid_task_graph")
    for tid, task in tasks.items():
        validate_id(tid, "task_id")
        if not isinstance(task, dict) or not isinstance(task.get("depends_on"), list):
            raise FlowError("invalid_task_dependencies:" + tid)
        for dep in task["depends_on"]:
            validate_id(dep, "dependency_id")
        if len(set(task["depends_on"])) != len(task["depends_on"]):
            raise FlowError("duplicate_dependency:" + tid)
    try:
        _dep_graph(tasks)
    except RecursionError as exc:
        raise FlowError("dependency_graph_depth_exceeds_runtime") from exc
