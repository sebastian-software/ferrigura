#!/usr/bin/env python3
"""Check an LLVM core coverage report against per-crate minimum gates."""

import argparse
import json
import os
from pathlib import Path
import re
import sys


METRICS = ("lines", "functions", "regions")
CRATE_PATTERN = re.compile(r"(?:^|/)crates/([^/]+)/src/")
ISSUE_MARKER = "<!-- core-coverage-gate -->"


def aggregate_by_crate(report):
    totals = {}
    for data in report["data"]:
        for entry in data["files"]:
            normalized = entry["filename"].replace("\\", "/")
            match = CRATE_PATTERN.search(normalized)
            if not match:
                continue
            crate = match.group(1)
            bucket = totals.setdefault(
                crate,
                {metric: {"covered": 0, "count": 0} for metric in METRICS},
            )
            for metric in METRICS:
                summary = entry["summary"][metric]
                bucket[metric]["covered"] += summary["covered"]
                bucket[metric]["count"] += summary["count"]
    return totals


def evaluate(report, gates):
    measured = aggregate_by_crate(report)
    failures = []
    rows = []
    for crate, thresholds in sorted(gates["crates"].items()):
        bucket = measured.get(crate)
        if not bucket:
            failures.append((crate, "all", None, None, 0, 0))
            rows.append((crate, None, thresholds))
            continue
        metrics_pct = {}
        for metric in METRICS:
            threshold = float(thresholds[metric])
            covered = bucket[metric]["covered"]
            count = bucket[metric]["count"]
            if count <= 0:
                failures.append((crate, metric, None, threshold, covered, count))
                metrics_pct[metric] = None
                continue
            pct = 100.0 * covered / count
            metrics_pct[metric] = (pct, covered, count)
            if pct < threshold:
                failures.append((crate, metric, pct, threshold, covered, count))
        rows.append((crate, metrics_pct, thresholds))
    return rows, failures


def format_cell(entry, threshold):
    if entry is None:
        return f"missing (gate >= {threshold:.2f}%)"
    pct, covered, count = entry
    missed = count - covered
    status = "FAIL" if pct < threshold else "ok"
    return f"{pct:.2f}% ({missed} missed, gate >= {threshold:.2f}%, {status})"


def render_markdown(rows, failures, run_url=None, commit_sha=None):
    lines = [
        ISSUE_MARKER,
        "One or more nightly Rust core coverage gates dropped below their configured threshold.",
        "",
    ]
    if commit_sha:
        lines.append(f"- **Commit:** `{commit_sha}`")
    if run_url:
        lines.append(f"- **Workflow run:** {run_url}")
    if commit_sha or run_url:
        lines.append("")

    lines.extend([
        "### Gate violations",
        "",
        "| Crate | Metric | Measured | Gate | Missed |",
        "| --- | --- | ---: | ---: | ---: |",
    ])
    for crate, metric, pct, threshold, covered, count in failures:
        measured_str = "missing" if pct is None else f"{pct:.2f}%"
        gate_str = "present" if threshold is None else f">= {threshold:.2f}%"
        missed_str = "—" if pct is None else str(count - covered)
        lines.append(f"| `{crate}` | {metric} | {measured_str} | {gate_str} | {missed_str} |")

    lines.extend([
        "",
        "### All core crates",
        "",
        "| Crate | Lines | Functions | Regions |",
        "| --- | --- | --- | --- |",
    ])
    for crate, metrics_pct, thresholds in rows:
        if metrics_pct is None:
            lines.append(f"| `{crate}` | missing | missing | missing |")
        else:
            cells = [
                format_cell(metrics_pct[metric], float(thresholds[metric]))
                for metric in METRICS
            ]
            lines.append(f"| `{crate}` | " + " | ".join(cells) + " |")
    lines.append("")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path, help="Path to LLVM coverage.json export.")
    parser.add_argument("gates", type=Path, help="Path to JSON gate thresholds.")
    parser.add_argument(
        "--markdown-out",
        type=Path,
        help="Optional path to write a Markdown gate report.",
    )
    args = parser.parse_args()

    report = json.loads(args.report.read_text(encoding="utf-8"))
    gates = json.loads(args.gates.read_text(encoding="utf-8"))
    if "crates" not in gates or not isinstance(gates["crates"], dict) or not gates["crates"]:
        sys.exit(f"{args.gates}: missing or empty 'crates' table")

    rows, failures = evaluate(report, gates)
    server = os.environ.get("GITHUB_SERVER_URL")
    repo = os.environ.get("GITHUB_REPOSITORY")
    run_id = os.environ.get("GITHUB_RUN_ID")
    run_url = f"{server}/{repo}/actions/runs/{run_id}" if (server and repo and run_id) else None
    commit_sha = os.environ.get("GITHUB_SHA")

    for crate, metric, pct, threshold, covered, count in failures:
        if pct is None:
            print(f"FAIL {crate} ({metric}): missing from report", file=sys.stderr)
        else:
            print(
                f"FAIL {crate} {metric}: {pct:.2f}% ({covered}/{count}) < {threshold:.2f}%",
                file=sys.stderr,
            )

    if args.markdown_out:
        args.markdown_out.parent.mkdir(parents=True, exist_ok=True)
        args.markdown_out.write_text(
            render_markdown(rows, failures, run_url=run_url, commit_sha=commit_sha),
            encoding="utf-8",
        )

    if failures:
        sys.exit(1)
    print(f"All {len(rows)} core coverage gates passed.")


if __name__ == "__main__":
    main()
