"""Compatibility value types; calibration and fitting run in Rust."""
from dataclasses import asdict, dataclass

if __package__:
    from .ballistic_trajectory import Bounds, _natural, _require, _digest_valid, call
else:
    from ballistic_trajectory import Bounds, _natural, _require, _digest_valid, call


@dataclass(frozen=True, slots=True)
class Sample:
    run_id: str
    task_id: str
    cohort: str
    source_sha256: str
    declared: Bounds
    observed_ms: int

    def __post_init__(self):
        _require(all(isinstance(x, str) and x for x in (self.run_id, self.task_id, self.cohort))
                 and self.source_sha256 is not None and _digest_valid(self.source_sha256)
                 and isinstance(self.declared, Bounds) and self.declared.upper is not None
                 and _natural(self.observed_ms), "invalid_calibration_sample")

    def json(self):
        return asdict(self)


def adjusted(bounds, correction):
    return Bounds(**call("adjusted", bounds=bounds.json(), correction=correction))


def _samples(rows):
    values = list(rows)
    _require(all(isinstance(s, Sample) for s in values), "invalid_calibration_sample")
    return [s.json() for s in values]


def fit(training, holdout, *, cohort):
    return call("fit", training=_samples(training), holdout=_samples(holdout), cohort=cohort)


def fit_ranked(training, holdout, *, cohort, target_per_mille=900):
    return call("fit", training=_samples(training), holdout=_samples(holdout),
                cohort=cohort, target_per_mille=target_per_mille)


def fit_empirical(training, holdout, *, cohort, target_per_mille, measurement_resolution_ms):
    return call("fit", training=_samples(training), holdout=_samples(holdout),
                cohort=cohort, target_per_mille=target_per_mille, empirical=True,
                measurement_resolution_ms=measurement_resolution_ms)
