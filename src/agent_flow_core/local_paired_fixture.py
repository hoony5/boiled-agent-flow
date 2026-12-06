"""Compatibility CLI for the native synthetic paired fixture generator."""
import argparse
import json
from pathlib import Path
from .evidence_native import native


def create(out):
    return Path(native("paired_fixture_create", out=str(out)))


def _args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    return parser.parse_args(argv)


def main(argv=None):
    args = _args(argv)
    result = native("paired_fixture", out=str(args.out))
    print(json.dumps(result, ensure_ascii=False, separators=(",", ":")))
    return int(result["result"]["status"] != "complete_pairs")


if __name__ == "__main__":
    raise SystemExit(main())
