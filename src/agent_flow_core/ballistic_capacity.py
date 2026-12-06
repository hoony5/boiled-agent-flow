"""Compatibility entry points; all capacity algorithms run in Rust."""
if __package__:
    from .ballistic_trajectory import _task_json, call
else:
    from ballistic_trajectory import _task_json, call


def schedule(tasks, max_workers, *, serialization_edges=()):
    return call("schedule", tasks=_task_json(tasks), max_workers=max_workers,
                serialization_edges=list(serialization_edges))


def optimize(tasks, max_workers, *, serialization_edges=(), node_budget=20_000):
    return call("schedule", tasks=_task_json(tasks), max_workers=max_workers,
                serialization_edges=list(serialization_edges), node_budget=node_budget)


def compare(tasks, max_workers, *, serialization_edges=(), node_budget=None):
    return call("compare", tasks=_task_json(tasks), max_workers=max_workers,
                serialization_edges=list(serialization_edges), node_budget=node_budget)
