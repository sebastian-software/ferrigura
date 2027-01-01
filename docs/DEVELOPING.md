# Developing ferrigura

How to set up the repository, run the checks, and make the common kinds of change. The rules behind it are [0003](./decisions/0003-conventional-commits.md) (commit messages) and [0005](./decisions/0005-quality-gates.md) (what every change must pass).

## Setup

Cargo in this checkout sets `FERRIGURA_FONT_DIR` to `crates/ferrigura-text/tests/fixtures/defaults/fonts` for offline
tests and examples. These files are fixtures and inputs to the CDN package. To test a cold
download, run the built CLI directly outside Cargo with that variable unset and point
`FERRIGURA_FONT_CACHE` at an empty directory. See [Fonts](./fonts.md) and the [bundle inputs](../tools/font-catalog/README.md#default-font-bundle).

- **Rust:** the toolchain is pinned by `rust-toolchain.toml` (stable, with clippy and rustfmt); rustup installs it on first use.
- **Node.js and pnpm:** the tooling in `tools/port` needs Node.js 22.12 or newer and the pnpm version its `package.json` pins. With corepack (`corepack enable`), run pnpm from inside `tools/port`, where corepack finds that version; a pnpm installed on its own switches to it either way. The repository's root holds no JavaScript project, so every tooling command runs with `-C tools/port` or from inside it.
- **Chromium,** for browser font checks and visual regression: `pnpm -C tools/port exec playwright install chromium`.

```bash
pnpm -C tools/port install
```

`pnpm -C tools/port install` also installs the pre-commit hook, which formats and lints the staged files.

- **The README:** `README.md` is generated from `README.md.src` by [mdtheme](https://github.com/sebastian-software/mdtheme), which frames it with the Sebastian Software theme pinned in `mdtheme.yaml`. Edit the source, run `mise run readme:write`, and commit both. [mise](https://mise.jdx.dev) installs the mdtheme version that `mise.toml` and `mise.lock` pin; rendering fetches the theme from GitHub.

```bash
mise trust && mise install --locked
```

## The checks

[The CI workflow](../.github/workflows/ci.yml) is the source of truth for the
complete job matrix, commands and runner settings. The commands below cover
common local checks from the repository root. A push to `main` runs every job.
Pull requests need the `ci:macos` label for browser font checks and macOS
addon builds ([0005](./decisions/0005-quality-gates.md)).

Renovate adds `ci:macos` to minor and patch updates of development dependencies in
`tools/port/package.json` and `node/package.json` so the harness and native build
tools run through the macOS checks before automerge.

### Rust and feature combinations

The `rust` job sets `CARGO_PROFILE_TEST_DEBUG=line-tables-only` and
`CARGO_INCREMENTAL=0` to keep test artifacts within hosted runners' disk space.
Backtraces retain file names and line numbers; local build profiles are unchanged.

```bash
cargo fmt --all --check
```

```bash
cargo clippy --all-targets -- -D warnings
```

```bash
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
```

```bash
cargo test --workspace --no-fail-fast
```

The CLI enables TALA by default. CI also checks the facade separately so Cargo
uses the facade's own defaults. It tests the facade with TALA enabled and
the CLI with TALA disabled.

```bash
cargo clippy --locked -p ferrigura --all-targets -- -D warnings
cargo test --locked -p ferrigura
cargo test --locked -p ferrigura --features tala --test layout_engine
cargo test --locked -p ferrigura-cli --no-default-features --test cli
```

The `minimum-rust` job reads the facade's `rust-version` from Cargo metadata.
With that toolchain it builds the facade and CLI, runs the facade doctests
and TALA layout tests, renders a self-loop with `--layout-engine tala` and
checks the TALA notice in `--licenses`.

Two TALA checks need no Go. The first holds the port to its architecture
rules. The second fails when a checkpoint under `crates/ferrigura-tala/src/`
was recorded from a measured graph that `tools/tala-pilot/captures/` no longer
holds; its message names the command that records the checkpoint again with
the pinned Go reference. The weekly TALA parity workflow compares the
checkpoints themselves with Go.

```bash
cargo test --locked --manifest-path tools/tala-pilot/architecture/Cargo.toml
node tools/tala-pilot/check-recorded-inputs.mjs
```

For the TALA package check, run `cargo package --locked --all-features -p ferrigura-tala`.
CI opens the resulting `.crate` archive in `target/package/` and checks for
`LICENSE`, `LICENSE-GO`, `LICENSE-CSSCOLORPARSER`, `NOTICE.md`, `build.rs` and
`src/lib.rs`. The archive includes the Rust sources and the graph required by
`oracle-probes`. CI checks that test-only fixtures stay out of the package.

On x86 with FMA support, CI also exercises the fused multiply-add path.

```bash
RUSTFLAGS="-C target-feature=+fma" cargo test --release -p ferrigura-jsmath acos_fast_matches_fixed_point
```

The normal robustness test uses one small corpus seed per registered diagram type, three
character-boundary truncations per seed, strict XML parsing, and selected numeric geometry checks.
It also checks small and moderate nesting and subsequent renders for state leakage. To repeat the
cases in four separate child
processes with a shared 30-second deadline, run:

```bash
cargo test -p ferrigura --test robustness extended_robustness_in_bounded_children -- --ignored
```

The parent kills and reaps a child on timeout. This is a bounded regression check, not a memory
limit or cancellation inside `render`; services can apply their own process limits
([architecture](./ARCHITECTURE.md#limits)).

### Mermaid's conformance suite

`crates/ferrigura-syntax/tests/mermaid_corpus.rs` compares the parsers with Mermaid's verdicts on the texts of its conformance suite and its `e2e/diagrams`. To move to another version of Mermaid, check it out and write the texts again:

```bash
pnpm -C tools/port port:mermaid-corpus <Mermaid checkout>
cargo test -p ferrigura-syntax --test mermaid_corpus
```

The test names every text on which ferrigura newly differs or no longer differs. Fix the parser, or edit `known-differences.json` beside the texts and give the reason. The version and the numbers in [docs/diagrams/README.md](./diagrams/README.md#version-of-mermaid) follow the texts.

### Public API

The [1.x contract](./decisions/0022-stable-public-api.md) lists the supported
Rust, TypeScript, CLI, and configuration surfaces. Run the facade example and
compare the documented Rust error declarations with the contract.

```bash
cargo run --locked -p ferrigura --example public-api
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
python3 tools/api/check-rust-errors.py target/doc
```

The error declaration check uses the stable toolchain's generated documentation.
Review changes to the declaration file for source compatibility and keep
third-party types out of the error payloads. The packed Node.js check
compiles TypeScript examples against the installed npm facade and font catalog export.

### Node.js addon

Check the addon with just the sequence plugin, then build and load the native
library in Node.js with and without TALA. The Node.js tests use
`FERRIGURA_TEST_TALA`. The npm package build uses `FERRIGURA_PACKAGE_TALA`.

```bash
cargo test -p ferrigura-node --no-default-features --features sequence
node --test crates/ferrigura-node/test/render.test.mjs
FERRIGURA_TEST_TALA=1 node --test crates/ferrigura-node/test/render.test.mjs
```

### Harness and documentation

```bash
pnpm -C tools/port run lint
```

```bash
pnpm -C tools/port test
```

```bash
mise run readme:check
```

The macOS `browser-fonts` job runs these Chromium checks against ferrigura's font engine:

```bash
pnpm -C tools/port exec tsx text/registered-fonts.ts
pnpm -C tools/port run test:placeholder-coverage
pnpm -C tools/port run test:custom-font-renderers
pnpm -C tools/port run test:font-alias-browser
```

### Core coverage and visual review

[Core coverage](./core-coverage.md) explains how to measure a crate and inspect missed regions.
[Visual regression review](../tools/port/visual/README.md) compares the base and proposed renderings pixel by pixel and describes how to approve a difference.

### Snapshots and platform checks

The Linux arm64 job checks the corpus hashes and runs the TALA and JavaScript math tests. Run these on aarch64 to reproduce the job.

```bash
cargo test --release --test snapshots
cargo test --locked -p ferrigura-tala
cargo test --release -p ferrigura-jsmath
```

Each file has one hash covering ferrigura's rendering. The corpus tests decode HTML character references in fixture text before rendering, as Mermaid's e2e viewer does. A render error must match an explicit fixture entry in `crates/ferrigura/tests/support/corpus.rs`. `tools/snapshots/diff.sh` renders every changed file with the snapshot test's `maxTextSize` of 300,000. When this job fails, its log shows the diff of the manifest that the runner produces, and the `snapshot-manifest` artifact holds the two manifests. Someone on another architecture takes the new manifest from there.

The native matrix also captures the replay test's representative SVGs and publishes a report comparing each target with Linux arm64. The report records ordered elements, labels, embedded font styles and data hashes, and numeric geometry differences without applying a cross-target tolerance. A pull request includes macOS when it has the `ci:macos` label; a main or manually dispatched run includes all seven targets. The individual `native-replay-*` artifacts contain the captured SVGs.

A release build links with fat LTO in one codegen unit and can take minutes. Iterate with the dev profile and use `--release` for snapshots, the math checks and release artifacts.

## Updating snapshots

- **A change to shared code** (text, the unified renderer, configuration) must not move the output of other types unexpectedly: run the snapshots, and `tools/snapshots/diff.sh` shows which renders moved.
- **A change that moves the output on purpose** rewrites the snapshots in the same commit:

```bash
UPDATE_SNAPSHOTS=1 cargo test --release --test snapshots
```

On another architecture the rewrite gives hashes that CI does not accept. Commit the manifests from the `snapshot-manifest` artifact of the failed CI run instead, and review them with the `git diff` in its log.

[tools/port/README.md](../tools/port/README.md) lists the commands of `tools/port`, including formatting, browser font checks, visual regression, and corpus probes.

## The Node.js packages

From `node/`:

```bash
pnpm install --frozen-lockfile --ignore-scripts
```

For a local addon without TALA, run `pnpm build`. To reproduce the published
npm packages, enable TALA for the build and the checks that follow. The build
links the notices to the exact source at `HEAD`, so `crates/ferrigura-elk/`
and `crates/ferrigura-tala/` must have no uncommitted changes or untracked files.

```bash
export FERRIGURA_PACKAGE_TALA=1
pnpm build
```

Then `pnpm test`, `pnpm typecheck`, `pnpm lint`, `pnpm format:check` and `pnpm pack:check`; the last installs the packed facade and the host's platform package into a fresh project, runs the consumer smoke test, and typechecks the public API examples against the installed package. A local run exercises only the host's binary; CI builds and checks all seven targets ([0016](./decisions/0016-npm-packages-via-napi.md)).

When addon dependencies change, refresh the checked-in `node/ferrigura/NOTICE.md`
from the repository root. CI regenerates the notice with `--check` and audits the
full Cargo workspace with `cargo deny --locked --workspace check advisories licenses bans`.

```bash
cargo install cargo-about --locked --features cli --version 0.9.3
node node/scripts/write-dependency-notices.mjs
```

## Releases

release-please opens a release pull request from the commit messages on `main`; merging it tags `v<version>` and publishes the crates and npm packages ([0004](./decisions/0004-one-version-one-release.md)). Nothing else is needed for a release. Both registries require a successful CI push run on `main` for the tag’s exact commit. To retry a failed publish, select the release tag as the workflow ref and pass it as the `tag` input.

## The website

The standalone SVG animation preview runs with
`node tools/animation/preview.mjs` from the repository root, after building the
Node.js addon. It renders through the checkout's native `animation` option and
exports the resulting SVG unchanged.
See [the preview's README](../tools/animation/README.md) for its playback and
ordering rules.

The Ardo site in `homepage/` uses the shared Ferramenta page systems from
`ferramenta-family`: the dark Foundry edition of Monografie for the homepage, the
light Monografie header and footer on every other page, and the Ferra reading
layout for the documentation. Its only local stylesheet holds the homepage's
specimens and the largest height of a drawing, every rule under an `fgr-` class.
Its documentation routes are generated from the repository's canonical Markdown;
edit those source files rather than the ignored generated routes. The authored
entry guide lives in `homepage/content/`. The figures of the homepage's
checks come from the coverage table of `docs/diagrams/README.md` and the
snapshot manifest, and its render times from the render time section of
`docs/comparisons/README.md`; the figures of the match with Mermaid 12.4.1 that
ferrigura started from are a fixed record in `homepage/app/data/origin.json`.
Register a new top-level documentation page in the `featured` map of
`homepage/scripts/site-pages.mjs` under its navigation section, such as `guide/`.

From `homepage/`, run `pnpm install`, then `pnpm dev` for a local server.
Every Ferrigura drawing is generated from the current Rust source through
`homepage/scripts/source-renderer.mjs`. Run `pnpm sample:write` to refresh the
homepage specimens. All twelve gallery diagrams use the `auto` color scheme.
`pnpm typecheck` sets aside the `exactOptionalPropertyTypes` diagnostics in the
sources of `ferramenta-family`, which ships TypeScript, and reports every other one.
A diagram in the README or under `docs/` is an image, never a `mermaid` block:
write its text to `docs/images/<name>.mmd`, link `<name>.svg`, and run `pnpm docs-diagrams:write`,
which renders it in both color schemes. Commit generated
files with changes that move the output. `pnpm verify` checks the drawings
against the source, website code, rendered links and browser behavior. No
Mermaid runtime is shipped to render them in the visitor's browser. GitHub
Actions deploys the site from `main` to GitHub Pages.

## Font-input proofs

Default-output regressions are covered by the corpus and animation snapshots.

From `tools/port`, run `node --import tsx text/registered-fonts.ts` to compare real embedded
TrueType, CFF, CFF2, variable default-instance, mixed-design, and fallback-only metrics with Chromium.
It checks advances, ink extents and line metrics and writes `target/geometry/registered-fonts`.
Run `pnpm run test:custom-font-renderers` for the custom renderers (sequence, gantt, JSON, YAML, XY chart, quadrant chart) with two supplied primary
files; it checks loaded, computed font families and design roles and writes
`target/custom-font-renderers/computed-fonts.json`. Both commands use explicit local fixtures,
including licensed test-only OTF and variable fonts; they do not fetch fonts.
