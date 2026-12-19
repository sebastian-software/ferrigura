# Rust core coverage

The [Rust core coverage workflow](../.github/workflows/core-coverage.yml) runs weekly and on demand. The job summary lists covered, total, and missed lines, functions, and regions for each crate. Download the `rust-core-coverage` artifact and open `html/index.html` to see which code LLVM marked as uncovered.

The target is 100% measured coverage of core Rust source. The workflow reports the gaps and fails if a test or the reporting command fails. Coverage percentages have no pass threshold.

## Run locally

Install Python 3.9 or newer and the LLVM tools that match the checkout's Rust toolchain.

```bash
rustup component add llvm-tools-preview
python3 scripts/core-coverage.py
```

The report goes to `target/core-coverage/` and includes the Markdown table, the LLVM JSON file summary, and the annotated HTML. Instrumented Cargo builds use `target/core-coverage-build/cargo/`. For a faster measurement, select one or more core crates with `-p`. Give targeted runs separate output paths to keep the reports side by side.

```bash
python3 scripts/core-coverage.py -p ferrigura-path --output-dir target/path-coverage
python3 scripts/core-coverage.py -p ferrigura --features tala --output-dir target/facade-coverage
```

Use `--root /path/to/other-checkout` to measure a second checkout with the same script. Each checkout gets its own instrumented build directory.

## What the report measures

The full run executes Cargo's unit and integration test suites for the Rust facade and core crates with the facade's `tala` feature enabled. It reports compiler-mapped code in those crates' `src/` trees, including inline tests. The CLI, Node wrapper, third-party dependencies, build scripts, and standalone test sources are outside the report's source scope. Cargo also runs doctests. Their executions are outside the instrumentation used here. On a targeted run, the selected crates' tests and source files set the scope, so a crate can show different numbers than in the full run.

Coverage represents the current host and selected features. Code behind other target or feature conditions can require a separate build, and the compiler can leave some source out of its coverage mappings. Compare reports collected with the same host, Rust toolchain, package selection, and feature set. Inspect region coverage for missed expressions inside lines with some executed code.

## Reviewing tests

A useful test names a failure a user could observe. Use real inputs and an independent result, such as a browser measurement, a geometric invariant or an analytical solution. Prefer public integration tests for new cases so the assertion code itself cannot raise the measured percentage. Do not add mocks, exercise a branch without checking its result, or duplicate the implementation in the assertion.

Keep an unexplained gap visible. Remove dead paths only after establishing why they cannot occur. Only glue code is eligible for a coverage exclusion, with the reason at the exact source location. The harness has no per-file suppression list. Region counts describe LLVM coverage regions, not independent branch coverage.

## Pull request check

The [pull request coverage check](../.github/workflows/core-coverage-pr.yml) measures `ferrigura-path`, `ferrigura-cose`, `ferrigura-model`, `ferrigura-syntax`, `ferrigura-text`, `ferrigura-elk`, `ferrigura-render`, and `ferrigura` (with `--features tala`) on both revisions. The check fails if the proposed merge increases the count of missed lines, functions or regions. Adding covered test lines cannot offset a missed line by raising a percentage. Counts are aggregate, so review the changed code even when a new gap balances an old one.

Run the same comparison locally after generating both reports for a crate:

```sh
python3 scripts/core-coverage-diff.py target/path-base/coverage.json target/path-merge/coverage.json
```

## Mutation testing

Use [cargo-mutants](https://mutants.rs/) to check whether the suite detects changes to behavior. The first command below targets reflected control points, coordinate limits and rounding. The second scopes a run to changed path code.

```sh
cargo install --locked cargo-mutants --version 27.1.0
out=$(mktemp -d)
cargo mutants -p ferrigura-path -F 'smooth_control|round_scalar|is_valid ->' -j 1 --output "$out"
git diff origin/main...HEAD -- crates/ferrigura-path/src > "$out/changes.diff"
cargo mutants -p ferrigura-path --in-diff "$out/changes.diff" --output "$out/changed"
```

Inspect surviving mutants individually. A mathematically equivalent change needs no new assertion. Treat timeouts and unbuildable mutants separately from mutations caught by the tests.
