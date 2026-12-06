"""Conservative, evidence-pinned interval adjustment with held-out validation.

Uses completed comparable observations supplied by the host. No model calls,
probability guarantee, automatic plan revision or calibration data store.
"""
from __future__ import annotations

from dataclasses import dataclass

if __package__:
    from . import ballistic_trajectory as tr
else:
    import ballistic_trajectory as tr


@dataclass(frozen=True, slots=True)
class Sample:
    run_id: str
    task_id: str
    cohort: str
    source_sha256: str
    declared: tr.Bounds
    observed_ms: int

    def __post_init__(self):
        _validate(self)

    def json(self):
        return {"run_id": self.run_id, "task_id": self.task_id, "cohort": self.cohort,
                "source_sha256": self.source_sha256, "declared": self.declared.json(),
                "observed_ms": self.observed_ms}


def _validate(s):
    tr._require(all(isinstance(x, str) and x for x in (s.run_id, s.task_id, s.cohort)) and
                tr._digest_valid(s.source_sha256) and s.source_sha256 is not None and
                isinstance(s.declared, tr.Bounds) and s.declared.upper is not None and
                tr._natural(s.observed_ms), "invalid_calibration_sample")


def _unique(samples, cohort):
    rows = {}
    sources = {}
    for s in samples:
        tr._require(isinstance(s, Sample) and s.cohort == cohort, "calibration_cohort_mismatch")
        _source_identity(s, sources)
        key = (s.run_id, s.task_id)
        tr._require(key not in rows or rows[key] == s, "calibration_duplicate_conflict")
        rows[key] = s
    return [rows[k] for k in sorted(rows)]


def _source_identity(sample, sources):
    previous = sources.setdefault(sample.source_sha256, sample.run_id)
    tr._require(previous == sample.run_id, "calibration_source_identity_conflict")


def _runs(rows):
    return {s.run_id for s in rows}


def _adjustment(rows):
    return {"lower_expansion_ms": max(max(0, s.declared.lower-s.observed_ms) for s in rows),
            "upper_expansion_ms": max(max(0, s.observed_ms-s.declared.upper) for s in rows)}


def adjusted(bounds, correction):
    if correction is None:
        return bounds
    _check_correction(correction)
    lo = max(0, bounds.lower - correction["lower_expansion_ms"])
    hi = None if bounds.upper is None else bounds.upper + correction["upper_expansion_ms"]
    return tr.Bounds(lo, hi)


def _check_correction(correction):
    tr._require(isinstance(correction, dict) and set(correction) ==
                {"lower_expansion_ms", "upper_expansion_ms"} and
                all(tr._natural(x) for x in correction.values()), "invalid_calibration_correction")


def _coverage(rows, correction=None):
    outside = []
    for s in rows:
        b = adjusted(s.declared, correction)
        outside.append(max(0, b.lower - s.observed_ms, s.observed_ms - b.upper))
    return {"count": len(rows), "covered": sum(v == 0 for v in outside),
            "total_outside_ms": sum(outside), "distinct_run_ids": len(_runs(rows))}


def _report(train, test, cohort):
    enough = len(_runs(train)) >= 2 and bool(test)
    correction = _adjustment(train) if enough else None
    return {"schema_version": "ballistic-calibration.v1", "cohort": cohort,
            "status": "DESCRIPTIVE_HOLDOUT" if enough else "INSUFFICIENT_EVIDENCE",
            "correction": correction, "training": _coverage(train),
            "holdout_baseline": _coverage(test), "holdout_adjusted": _coverage(test, correction)}


def _partition(training, holdout, cohort):
    tr._require(isinstance(cohort, str) and cohort, "calibration_cohort_required")
    train, test = _unique(training, cohort), _unique(holdout, cohort)
    tr._require(not (_runs(train) & _runs(test)), "calibration_run_leakage")
    tr._require(not ({s.source_sha256 for s in train} & {s.source_sha256 for s in test}),
                "calibration_source_leakage")
    return train, test


def fit(training, holdout, *, cohort: str):
    """Widen using training only; evaluate separate run IDs."""
    train, test = _partition(training, holdout, cohort)
    result = _report(train, test, cohort)
    result.update(statistical_confidence=None, automatic_plan_revision=False,
                  training_sha256=tr.digest([s.json() for s in train]),
                  holdout_sha256=tr.digest([s.json() for s in test]))
    return result


def _run_scores(rows):
    scores = {}
    for s in rows:
        residual = max(0, s.declared.lower-s.observed_ms, s.observed_ms-s.declared.upper)
        scores[s.run_id] = max(scores.get(s.run_id, 0), residual)
    return sorted(scores.values())


def _ranked(train, test, target):
    scores = _run_scores(train)
    rank = ((len(scores)+1)*target + 999)//1000
    enough = rank <= len(scores) and bool(test)
    expansion = scores[rank-1] if enough else None
    correction = None if expansion is None else {
        "lower_expansion_ms": expansion, "upper_expansion_ms": expansion}
    return rank, correction


def _sharpness(rows, correction):
    return sum(adjusted(s.declared, correction).upper -
               adjusted(s.declared, correction).lower for s in rows)


def _ranked_report(train, test, target, cohort):
    rank, correction = _ranked(train, test, target)
    result = _ranked_meta(rank, correction, target, cohort)
    result.update(training=_coverage(train), holdout_baseline=_coverage(test),
                  holdout_adjusted=_coverage(test, correction) if correction is not None else None)
    return _widths(result, test, correction)


def _ranked_meta(rank, correction, target, cohort):
    return {"schema_version": "ballistic-ranked-calibration.v1", "cohort": cohort,
            "status": "DESCRIPTIVE_RANK_HOLDOUT" if correction is not None else "INSUFFICIENT_RANK_EVIDENCE",
            "correction": correction, "target_per_mille": target, "rank": rank}


def _widths(result, test, correction):
    result["holdout_total_width_ms"] = {"baseline": _sharpness(test, None),
        "adjusted": None if correction is None else _sharpness(test, correction)}
    result["holdout_run_coverage"] = {"baseline": _run_coverage(test, 0),
        "adjusted": None if correction is None else _run_coverage(test, correction["upper_expansion_ms"])}
    return result


def _run_coverage(rows, expansion):
    scores = _run_scores(rows)
    return {"count": len(scores), "covered": sum(score <= expansion for score in scores)}


def fit_ranked(training, holdout, *, cohort: str, target_per_mille=900):
    """Finite-sample rank adjustment; exchangeability is NOT established here."""
    tr._require(type(target_per_mille) is int and 0 < target_per_mille < 1000,
                "invalid_calibration_target")
    train, test = _partition(training, holdout, cohort)
    return _ranked_seal(_ranked_report(train, test, target_per_mille, cohort), train, test)


def _ranked_seal(result, train, test):
    result.update(statistical_confidence=None, exchangeability_verified=False,
                  automatic_plan_revision=False,
                  training_sha256=tr.digest([s.json() for s in train]),
                  holdout_sha256=tr.digest([s.json() for s in test]))
    return result
