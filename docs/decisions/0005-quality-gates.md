# 0005 Quality gates

**Scope:** what every change to `main` must pass, locally and in CI (`.github/workflows/ci.yml`). It does not cover what a release adds on top ([0004](./0004-one-version-one-release.md)).

## Decision

Every push to `main` runs the whole suite, and a change lands only with it green. Nothing is switched off to make it green.

- **Rust:** `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace` and `cargo test --workspace`. The workspace denies `unsafe_code`.
- **Public API:** the Rust consumer example and rustdoc error declaration check, plus TypeScript consumer examples against the installed npm tarball ([0022](./0022-stable-public-api.md)).
- **Rust dependencies:** `cargo deny --locked --workspace check advisories licenses bans` checks all workspace features against RustSec and `deny.toml`.
- **Tooling and repository formatting:** `pnpm -C tools/port run lint` (tsc, oxlint, oxfmt over the repository's Markdown, JSON, YAML and TypeScript) and `pnpm -C tools/port test`.
- **Browser font checks:** Chromium on macOS verifies registered font metrics, placeholder fallback, supplied font families across custom renderers, and host font aliases ([0015](./0015-differential-testing.md)).
- **Snapshots:** `cargo test --release --test snapshots` pins the output of the whole corpus by hashes, taken on aarch64. CI runs it on a Linux arm64 runner.
- **Core coverage:** pull requests gate uncovered lines, functions, and regions across the core crates; nightly runs check all ten core crates and sync tracking issues ([core-coverage.md](../core-coverage.md)).
- **Visual regression:** pull requests render the visual corpus before and after the change in Chromium and report exact pixel differences (`tools/port/visual/`).
- **npm packages:** the native build matrix and the package checks of `node/` ([0016](./0016-npm-packages-via-napi.md)).
- **Pull requests** run every job that a Linux or Windows runner can. The browser font checks and the macOS addon build need a macOS runner, which queues for an hour, so a pull request runs them only with the label `ci:macos`; the push to `main` runs them for every merge, and the release reads that run ([0016](./0016-npm-packages-via-napi.md)). CI runs once per pull request, for its merge commit, not again for the push to its branch.
- **Every push to `main` runs to the end.** Its concurrency group is its own commit, so a later merge neither cancels it nor replaces it while it waits for a macOS runner; the release needs the green run of its exact commit. A pull request keeps one group per ref, and a newer run cancels the older one.

## Why

ferrigura pins its output by snapshots, verifies layout engines against their captured corpora, and checks font measurement against Chromium ([0015](./0015-differential-testing.md)). That promise holds only while every check that defines it runs for every change that reaches `main`; a check that is skipped once stops meaning anything. A difference that only Chromium on macOS shows is found on the merge rather than before it; the pull request still runs the Rust suite, snapshots, core coverage, visual regression, and the other platforms, and the label brings the macOS checks forward when a change touches text or macOS packaging.

## Consequences

- A change that moves the output on purpose rewrites the snapshots with `UPDATE_SNAPSHOTS=1` in the same commit and says why; `tools/snapshots/diff.sh` shows which renders moved.
- A change in shared code must not change the output of the other diagram types. The snapshots show it if it does.
- A ported spec that cannot pass is marked `#[ignore = "port: <reason>"]`, not deleted, so that the count of ignored tests stays visible. Tests that only print diagnostics are ignored as `diagnostic:` or `logging:` and run by hand.
- The pre-commit hook (`tools/port/.husky`, lint-staged) formats and lints the staged files; it needs `pnpm` on the `PATH`.

## Related

[0003](./0003-conventional-commits.md), [0015](./0015-differential-testing.md), [DEVELOPING.md](../DEVELOPING.md) for the commands.
