#!/usr/bin/env python3
"""Measure Rust core source coverage with Cargo and rustup's LLVM tools."""

import argparse
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
METRICS = ("lines", "functions", "regions")


def output(*command):
    return subprocess.check_output(command, text=True)


def llvm_tools():
    host = next(line[6:] for line in output("rustc", "-vV").splitlines() if line.startswith("host: "))
    tools = Path(output("rustc", "--print", "sysroot").strip()) / "lib" / "rustlib" / host / "bin"
    if not all((tools / name).is_file() for name in ("llvm-cov", "llvm-profdata")):
        sys.exit("Install the toolchain's LLVM tools with rustup component add llvm-tools-preview.")
    return tools


def test_artifacts(packages, build_dir, profiles, features):
    env = os.environ.copy()
    # Use Cargo's encoded flags to preserve flags that contain spaces.
    flags = env.get("CARGO_ENCODED_RUSTFLAGS")
    rustflags = flags.split("\x1f") if flags else shlex.split(env.get("RUSTFLAGS", ""))
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([*rustflags, "-C", "instrument-coverage"])
    env["CARGO_INCREMENTAL"] = "0"
    env["FERRIGURA_OFFLINE"] = "1"
    env["LLVM_PROFILE_FILE"] = str(profiles / "%m-%p.profraw")

    command = ["cargo", "test", "--locked", "--target-dir", str(build_dir), "--message-format=json"]
    for package in packages:
        command.extend(["-p", package])
    if features:
        command.extend(["--features", features])

    artifacts = set()
    with subprocess.Popen(command, env=env, text=True, stdout=subprocess.PIPE) as cargo:
        for line in cargo.stdout:
            try:
                message = json.loads(line)
            except ValueError:
                print(line, end="", flush=True)
                continue
            if not isinstance(message, dict):
                print(line, end="", flush=True)
            elif message.get("reason") == "compiler-message":
                print(message["message"]["rendered"] or "", file=sys.stderr, end="")
            elif (
                message.get("reason") == "compiler-artifact"
                and message.get("executable")
                and "custom-build" not in message["target"]["kind"]
            ):
                artifacts.add(message["executable"])
        if cargo.wait():
            sys.exit(cargo.returncode)
    if not artifacts:
        sys.exit("Cargo did not report any test executables.")
    return sorted(artifacts)


def summary(report, packages, root):
    headings = ["Crate", "Lines", "Functions", "Regions"]
    rows = [
        "Compiler-mapped core source coverage, including inline tests in `src/`.",
        "",
        "| " + " | ".join(headings) + " |",
        "| --- | ---: | ---: | ---: |",
    ]
    for package in packages:
        part = f"crates/{package}/src"
        files = [
            file["summary"]
            for data in report["data"]
            for file in data["files"]
            if (root / file["filename"]).is_relative_to(root / part)
        ]
        if not files:
            sys.exit(f"LLVM did not report coverage mappings for {package}.")
        cells = []
        for metric in METRICS:
            total = sum(file[metric]["count"] for file in files)
            covered = sum(file[metric]["covered"] for file in files)
            if total:
                missed = total - covered
                percent = f"{100 * covered / total:.2f}"
                if missed and percent == "100.00":
                    percent = ">99.99"
                cells.append(f"{covered}/{total} ({percent}%, {missed} missed)")
            else:
                cells.append("—")
        rows.append("| " + " | ".join([package, *cells]) + " |")
    return "\n".join(rows) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("-p", "--package", action="append", help="Run coverage for a core crate. Repeatable.")
    parser.add_argument("--features", help="Cargo features. Defaults to ferrigura/tala for the full run.")
    parser.add_argument("--root", type=Path, default=ROOT, help="Checkout to measure.")
    parser.add_argument("--output-dir", type=Path, help="Defaults to target/core-coverage in the checkout.")
    args = parser.parse_args()
    root = args.root.resolve()
    output_dir = args.output_dir.resolve() if args.output_dir else root / "target/core-coverage"
    if not (root / "Cargo.toml").is_file():
        parser.error(f"no Cargo.toml at {root}")
    os.chdir(root)

    core = sorted(
        path.parent.parent.name
        for path in (root / "crates").glob("*/src/lib.rs")
        if path.parent.parent.name not in {"ferrigura-node", "ferrigura-cli"}
    )
    packages = sorted(set(args.package)) if args.package else core
    if unknown := set(packages) - set(core):
        parser.error(f"unknown core package(s): {', '.join(sorted(unknown))}")
    features = args.features if args.features is not None else ("" if args.package else "ferrigura/tala")

    tools = llvm_tools()
    data_dir = root / "target/core-coverage-build"
    data_dir.mkdir(parents=True, exist_ok=True)
    output_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="run-", dir=data_dir) as temp:
        run = Path(temp)
        artifacts = test_artifacts(packages, data_dir / "cargo", run, features)
        profiles = sorted(run.glob("*.profraw"))
        if not profiles:
            sys.exit("No raw coverage profiles were recorded.")
        profile = run / "coverage.profdata"
        profile_list = run / "profiles.txt"
        profile_list.write_text(
            "".join(f"1,{file}\n" for file in profiles), encoding="utf-8"
        )
        subprocess.run(
            [tools / "llvm-profdata", "merge", "-sparse", "-o", profile,
             f"--input-files={profile_list}"],
            check=True,
        )

        names = "|".join(re.escape(package) for package in packages)
        source_pattern = rf"^(\./)?({re.escape(str(root))}/)?crates/({names})/src/"
        objects = [flag for artifact in artifacts for flag in ("-object", artifact)]
        llvm_args = [f"-instr-profile={profile}", f"-include-filename-regex={source_pattern}", *objects]
        exported = subprocess.run(
            [tools / "llvm-cov", "export", "-summary-only", *llvm_args],
            check=True, capture_output=True, text=True,
        )
        report = exported.stdout
        table = summary(json.loads(report), packages, root)
        if exported.stderr:
            print(exported.stderr, file=sys.stderr, end="")
            table += "\nLLVM reported diagnostics. Check the job log before using these figures.\n"
        subprocess.run(
            [tools / "llvm-cov", "show", "-format=html", f"-output-dir={run / 'html'}",
             "-show-line-counts-or-regions", *llvm_args],
            check=True,
        )

        html = output_dir / "html"
        shutil.copytree(run / "html", html, dirs_exist_ok=True)
        (output_dir / "summary.md").write_text(table, encoding="utf-8")
        (output_dir / "coverage.json").write_text(report, encoding="utf-8")
    print(table, end="")
    print(f"Browse {html / 'index.html'} for uncovered lines and regions.")


if __name__ == "__main__":
    main()
