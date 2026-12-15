"""Compare uncovered counts from two LLVM source reports for the same core."""

import json
from pathlib import Path
import sys


def misses(path):
    (data,) = json.loads(Path(path).read_text(encoding="utf-8"))["data"]
    result = {}
    for key in ("lines", "functions", "regions"):
        metric = data["totals"][key]
        if not (0 <= metric["covered"] <= metric["count"] and metric["count"] > 0):
            sys.exit(f"{path}: missing or invalid coverage for {key}")
        result[key] = metric["count"] - metric["covered"]
    return result


if __name__ == "__main__":
    base, candidate = map(misses, sys.argv[1:])
    for name in base:
        print(f"Uncovered {name}: {base[name]} -> {candidate[name]}")
    if any(candidate[name] > base[name] for name in base):
        sys.exit("Uncovered code increased. Review the annotated coverage reports.")
