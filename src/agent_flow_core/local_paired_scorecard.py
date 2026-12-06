"""Compatibility CLI for the native pinned paired scorecard."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import sys

from .contracts import FlowError
from .evidence_native import native

VERSION = "agent-flow-local-paired-scorecard.v1"
FROZEN_VERSION = "agent-flow-local-paired-scorecard.v2"
ARMS = ("direct", "agent_flow")
NUMBERS = ("duration_seconds", "model_calls", "input_tokens", "output_tokens", "cost_usd")


def compare(suite_file, pinned_sha):
    return native("paired_compare", suite_file=str(suite_file), suite_sha256=pinned_sha)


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
