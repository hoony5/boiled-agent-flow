"""Frozen paired benchmark using SHA-pinned, operator-supplied local QA data.

Only loads verified JUnit/TRX reports. Never calls models, launches tests, or
replaces missing costs with zero. A report hash is not provider authentication.
"""
from __future__ import annotations

import argparse
import json
import math
import statistics
import sys
from pathlib import Path

from .contracts import FlowError, sha
from .local_declarative_qa import _bounded_file
from .local_test_report_qa import evaluate as evaluate_report
from .path_contract import is_link, safe_relative

VERSION = "agent-flow-local-paired-scorecard.v1"
FROZEN_VERSION = "agent-flow-local-paired-scorecard.v2"
ARMS = ("direct", "agent_flow")
NUMBERS = ("duration_seconds", "model_calls", "input_tokens", "output_tokens", "cost_usd")


def compare(suite_file, pinned_sha):
    source = Path(suite_file)
    payload = _pinned_suite(source, pinned_sha)
    if isinstance(payload, dict) and payload.get("version") == FROZEN_VERSION:
        from .local_paired_frozen import compare_frozen
        return compare_frozen(source.parent, payload, pinned_sha)
    rows = _trials(source.parent, _contract(payload))
    return _summary(payload, rows, pinned_sha)


def _pinned_suite(source, pinned_sha):
    raw = _bounded_file(source, 2_000_000)
    if sha(raw) != pinned_sha:
        raise FlowError("paired_suite_sha_changed")
    return json.loads(raw)


def _contract(data):
    if not isinstance(data, dict) or set(data) != {"version", "cases", "repetitions", "trials"}:
        raise FlowError("paired_suite_fields_invalid")
    if data["version"] != VERSION:
        raise FlowError("paired_suite_version_invalid")
    _dimensions(data)
    return data


def _dimensions(data):
    names, count = data["cases"], data["repetitions"]
    if not isinstance(names, dict) or not 1 <= len(names) <= 40:
        raise FlowError("paired_cases_invalid")
    if type(count) is not int or not 1 <= count <= 10:
        raise FlowError("paired_repeat_invalid")
    if not isinstance(data["trials"], list) or len(data["trials"]) > 800:
        raise FlowError("paired_trial_count_invalid")
    _test_ids(names)


def _test_ids(names):
    for case, accepted in names.items():
        if not isinstance(case, str) or not case or len(case) > 100:
            raise FlowError("paired_case_id_invalid")
        from .local_declarative_qa import _ids
        _ids(accepted)


def _trials(root, suite):
    rows = {}
    for entry in suite["trials"]:
        key = _key(entry, suite)
        if key in rows:
            raise FlowError("paired_duplicate_trial")
        rows[key] = _trial(root, entry, suite["cases"][key[0]])
    return rows


def _key(entry, suite):
    _trial_fields(entry)
    case, repeat, arm = entry["case"], entry["repeat"], entry["arm"]
    if not isinstance(case, str) or case not in suite["cases"]:
        raise FlowError("paired_unknown_trial_identity")
    if not isinstance(arm, str) or arm not in ARMS:
        raise FlowError("paired_unknown_trial_identity")
    return _repeat_key(case, repeat, arm, suite)


def _trial_fields(entry):
    if not isinstance(entry, dict) or set(entry) != {"case", "repeat", "arm", "report", "usage"}:
        raise FlowError("paired_trial_fields_invalid")


def _repeat_key(case, repeat, arm, suite):
    if type(repeat) is not int or not 1 <= repeat <= suite["repetitions"]:
        raise FlowError("paired_trial_repeat_invalid")
    return case, repeat, arm


def _trial(root, row, expected):
    report = row["report"]
    if not isinstance(report, dict) or set(report) != {"path", "sha256", "format"}:
        raise FlowError("paired_report_fields_invalid")
    path = _safe_file(root, report["path"])
    return _trial_result(row, expected, report, path)


def _trial_result(row, expected, report, path):
    proof = evaluate_report(path, report["sha256"], row["case"], expected,
                            report["format"])
    return {"passed": proof["failed"] == 0, "qa_sha256": report["sha256"],
            "usage": _usage(row["usage"]), "independent_product_qa": False}


def _safe_file(root, name):
    rel = safe_relative(name)
    path = root / rel
    if not path.resolve().is_relative_to(root.resolve()):
        raise FlowError("paired_evidence_outside_suite_root")
    parents = (root / Path(*rel.parts[:i]) for i in range(1, len(rel.parts) + 1))
    if is_link(root) or any(is_link(part) for part in parents):
        raise FlowError("paired_evidence_link_forbidden")
    return path


def _usage(value):
    if value is None:
        return None
    if not isinstance(value, dict) or set(value) != {*NUMBERS, "source"}:
        raise FlowError("paired_usage_fields_invalid")
    if value["source"] not in {"operator_report", "provider_cli_report"}:
        raise FlowError("paired_usage_source_invalid")
    for key in NUMBERS:
        _metric(value[key], key)
    return value


def _metric(value, key):
    if value is None:
        return
    if type(value) not in (int, float) or value < 0 or value > 10**15:
        raise FlowError("paired_usage_number_invalid:" + key)
    if type(value) is float and not math.isfinite(value):
        raise FlowError("paired_usage_number_invalid:" + key)
    if key in {"model_calls", "input_tokens", "output_tokens"} and type(value) is not int:
        raise FlowError("paired_usage_number_invalid:" + key)


def _summary(suite, rows, pinned):
    paired, missing = _pairs(suite, rows)
    direct, flow = _arm(paired, "direct"), _arm(paired, "agent_flow")
    return {**_pair_summary(suite, paired, missing, pinned),
            "trial_receipts": _trial_receipts(rows),
            "direct": direct, "agent_flow": flow,
            "outcomes": _outcomes(paired),
            "paired_cases": _paired_cases(suite, rows),
            "pass_rate_delta_percentage_points": _pass_delta(direct, flow)}


def _pass_delta(direct, flow):
    a, b = direct["pass_rate_percent"], flow["pass_rate_percent"]
    return round(b - a, 2) if a is not None and b is not None else None


def _paired_cases(suite, rows):
    result = []
    for case in suite["cases"]:
        for number in range(1, suite["repetitions"] + 1):
            row = _pair_case(rows, case, number)
            if row is not None:
                result.append(row)
    return result


def _pair_case(rows, case, number):
    direct = rows.get((case, number, "direct"))
    flow = rows.get((case, number, "agent_flow"))
    if direct is None or flow is None:
        return None
    return {"case": case, "repeat": number, "direct_passed": direct["passed"],
            "agent_flow_passed": flow["passed"],
            "direct_qa_sha256": direct["qa_sha256"],
            "agent_flow_qa_sha256": flow["qa_sha256"]}


def _pair_summary(suite, paired, missing, pinned):
    return {"status": "complete_pairs" if not missing else "incomplete_pair_coverage",
            "suite_sha256": pinned, "expected_pairs": len(suite["cases"]) * suite["repetitions"],
            "comparable_pairs": len(paired), "incomplete_pairs": missing,
            "independent_product_qa": False, "usage_independently_authenticated": False,
            "model_calls_by_comparator": 0}


def _trial_receipts(rows):
    return [_receipt(key, rows[key]) for key in sorted(rows)]


def _receipt(key, row):
    result = {"case": key[0], "repeat": key[1], "arm": key[2],
            "qa_sha256": row["qa_sha256"], "passed": row["passed"],
            "source": row["usage"]["source"] if row["usage"] else "unreported"}
    for field in ("input_sha256", "output_sha256", "rubric_sha256",
                  "reported_passed", "declarative_passed"):
        if field in row:
            result[field] = row[field]
    return result


def _pairs(suite, rows):
    complete, missing = [], []
    for case in suite["cases"]:
        for repeat in range(1, suite["repetitions"] + 1):
            trial = {arm: rows.get((case, repeat, arm)) for arm in ARMS}
            if all(trial.values()):
                complete.append(trial)
            else:
                missing.append({"case": case, "repeat": repeat,
                                "missing": [arm for arm in ARMS if trial[arm] is None]})
    return complete, missing


def _arm(pairs, arm):
    count = sum(x[arm]["passed"] for x in pairs)
    return {"evaluated": len(pairs), "passed_reported_tests": count,
            "pass_rate_percent": round(100 * count / len(pairs), 2) if pairs else None,
            **_arm_usage(pairs, arm)}


def _arm_usage(pairs, arm):
    return {"duration": _total(pairs, arm, "duration_seconds"),
            "reported_cost_usd": _total(pairs, arm, "cost_usd"),
            "reported_model_calls": _total(pairs, arm, "model_calls"),
            "reported_input_tokens": _total(pairs, arm, "input_tokens"),
            "reported_output_tokens": _total(pairs, arm, "output_tokens")}


def _total(pairs, arm, key):
    ordered = sorted(_paired_values(pairs, arm, key))
    return {**_distribution(ordered),
            "total": round(sum(ordered), 6) if pairs and
            len(ordered) == len(pairs) else None}


def _paired_values(pairs, arm, key):
    other = ARMS[1 - ARMS.index(arm)]
    return [pair[arm]["usage"][key] for pair in pairs
            if pair[arm]["usage"] and pair[other]["usage"]
            and pair[arm]["usage"][key] is not None
            and pair[other]["usage"][key] is not None]


def _distribution(ordered):
    p95 = ordered[max(0, math.ceil(len(ordered) * .95) - 1)] if ordered else None
    return {"samples": len(ordered),
            "p50": round(statistics.median(ordered), 3) if ordered else None,
            "p95": round(p95, 3) if p95 is not None else None}


def _outcomes(pairs):
    both = sum(x["direct"]["passed"] and x["agent_flow"]["passed"] for x in pairs)
    flow = sum(x["agent_flow"]["passed"] and not x["direct"]["passed"] for x in pairs)
    direct = sum(x["direct"]["passed"] and not x["agent_flow"]["passed"] for x in pairs)
    return {"both": both, "agent_flow_only": flow, "direct_only": direct,
            "neither": len(pairs) - both - flow - direct}


def _args(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--suite", type=Path, required=True)
    parser.add_argument("--suite-sha256", required=True)
    parser.add_argument("--out", type=Path)
    return parser.parse_args(argv)


def main(argv=None):
    args = _args(argv)
    try:
        outcome = _evaluate_write(args)
    except (FlowError, OSError, ValueError, KeyError, TypeError) as exc:
        print(json.dumps({"status": "blocked", "reason": str(exc)}), file=sys.stderr)
        return 2
    print(json.dumps(outcome, ensure_ascii=False, indent=2))
    return 0


def _evaluate_write(args):
    outcome = compare(args.suite, args.suite_sha256)
    if args.out:
        with args.out.open("x", encoding="utf-8") as stream:
            json.dump(outcome, stream, ensure_ascii=False, indent=2)
    return outcome


if __name__ == "__main__":
    raise SystemExit(main())
