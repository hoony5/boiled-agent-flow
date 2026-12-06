"""Compatibility entry points; remaining-capacity projection runs in Rust."""
if __package__:
    from .ballistic_trajectory import _task_json, _snapshot, call
else:
    from ballistic_trajectory import _task_json, _snapshot, call


def remaining(tasks, replay, max_workers, *, serialization_edges=(), as_of_ms=None):
    return call("remaining", tasks=_task_json(tasks), replay=_snapshot(replay),
                max_workers=max_workers, serialization_edges=list(serialization_edges),
                as_of_ms=as_of_ms)


def _from_projection(tasks, edges, projection, max_workers):
    return call("from_projection", tasks=_task_json(tasks), projection=projection,
                serialization_edges=list(edges), max_workers=max_workers)
