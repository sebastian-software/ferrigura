# Developing ferrigura

How to set up the repository, run the checks, and make the common kinds of change. The rules behind it are [0003](./decisions/0003-conventional-commits.md) (commit messages) and [0005](./decisions/0005-quality-gates.md) (what every change must pass).

## Setup

Cargo in this checkout sets `FERRIGURA_FONT_DIR` to `crates/ferrigura-text/tests/fixtures/defaults/fonts` for offline
tests and examples. These files are fixtures and inputs to the CDN package. To test a cold
download, run the built CLI directly outside Cargo with that variable unset and point
`FERRIGURA_FONT_CACHE` at an empty directory. See [Fonts](./fonts.md).

- **Rust:** the toolchain is pinned by `rust-toolchain.toml` (stable, with clippy and rustfmt); rustup installs it on first use.
- **Node.js and pnpm:** the harness in `tools/port` needs Node.js 22.12 or newer and the pnpm version its `package.json` pins. With corepack (`corepack enable`), run pnpm from inside `tools/port`, where corepack finds that version; a pnpm installed on its own switches to it either way. The repository's root holds no JavaScript project, so every harness command runs with `-C tools/port` or from inside it.
- **The reference:** `tools/reference/setup.sh` builds upstream Mermaid at the pin with its patches into `target/reference/<commit>`, in about half a minute the first time ([0014](./decisions/0014-upstream-reference-at-a-pin.md)). The harness takes it from there, or from `REFERENCE_ROOT`.
- **Chromium,** for the geometry runs: `pnpm -C tools/port exec playwright install chromium`.

```bash
pnpm -C tools/port install
```

```bash
tools/reference/setup.sh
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
Pull requests need the `ci:macos` label for geometry comparisons and macOS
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

The pie parser job checks header rules against the reference with
`pnpm -C tools/port port:check-header`. The macOS geometry job adds these
Chromium checks to the [per-diagram comparisons](#checking-a-change-against-the-reference).
It also runs a flowchart with plain and Markdown labels and a sequence diagram with
Atkinson Hyperlegible Mono as the primary fixture font. Set `FERRIGURA_GEOMETRY_FONT=mono`
for the alternate font. Its reports use `generic-<type>-mono-geometry.json`.

```bash
pnpm -C tools/port exec tsx text/registered-fonts.ts
pnpm -C tools/port run test:placeholder-coverage
pnpm -C tools/port run test:custom-font-renderers
pnpm -C tools/port run test:font-alias-browser
pnpm -C tools/port port:scope-pie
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

Each file has two hashes: the default rendering's and `compat`'s. The corpus tests decode HTML character references in fixture text before rendering, as Mermaid's e2e viewer does. A render error must match an explicit fixture entry in `crates/ferrigura/tests/support/corpus.rs`. `tools/snapshots/diff.sh` renders both modes for every changed file with the snapshot test's `maxTextSize` of 300,000. When this job fails, its log shows the diff of the manifest that the runner produces, and the `snapshot-manifest` artifact holds the two manifests. Someone on another architecture takes the new manifest from there.

The native matrix also captures the replay test's representative SVGs and publishes a report comparing each target with Linux arm64. The report records ordered elements, labels, embedded font styles and data hashes, and numeric geometry differences without applying a cross-target tolerance. A pull request includes macOS when it has the `ci:macos` label; a main or manually dispatched run includes all seven targets. The individual `native-replay-*` artifacts contain the captured SVGs.

A release build links with fat LTO in one codegen unit and can take minutes. Iterate with the dev profile and use `--release` for snapshots, the math checks and release artifacts.

## Checking a change against the reference

- **A parser change:** `pnpm -C tools/port port:diff <type>` compares the canonical models of ferrigura and the reference on every input of the type.
- **Accessibility metadata:** `pnpm -C tools/port exec tsx geometry/accessibility.ts` compares roles, accessible texts and their ID references with the reference on one case per registered type, with and without metadata. It uses a fresh reference page per render because Mermaid shares some diagram state. For flowcharts and pie charts, ferrigura exposes `<` and `&` as characters in the accessible description. The check verifies both that text and the literal entity references in Mermaid's output. The test in `crates/ferrigura/tests/accessibility.rs` also checks two distinct SVG IDs and repeated renderer use.
- **A renderer change:** `pnpm -C tools/port port:geometry <type>` renders the fixtures and probes with the reference and with ferrigura's `compat` in Chromium and compares the geometry. The summary records the fixed clock and random seed used by the comparison. `--filter <text>` narrows the fixtures and `--images <dir>` writes side-by-side PNGs.
- **Flowcharts:** `pnpm -C tools/port port:geometry-flowchart` checks `compat` against the reference, and its ELK input too ([0019](./decisions/0019-mermaid-geometry-with-compat.md)). The default rendering has no comparison with the reference: its own tests (`crates/ferrigura/tests/design.rs`) and the snapshots hold it ([0023](./decisions/0023-the-default-rendering.md)).
- **A change to shared code** (text, the unified renderer, configuration) must not move the output of other types: run the snapshots, and `tools/snapshots/diff.sh` shows which renders moved.
- **A change that moves the output on purpose** rewrites the snapshots in the same commit:

```bash
UPDATE_SNAPSHOTS=1 cargo test --release --test snapshots
```

On another architecture the rewrite gives hashes that CI does not accept. Commit the manifests from the `snapshot-manifest` artifact of the failed CI run instead, and review them with the `git diff` in its log.

[tools/port/README.md](../tools/port/README.md) lists every command of the harness, the run types, and the scripts that regenerate the corpora and fixtures.

## A difference from the reference

Every difference has one place ([0014](./decisions/0014-upstream-reference-at-a-pin.md)):

- ferrigura is wrong: fix ferrigura.
- ferrigura is behind a newer Mermaid: a `pending` entry in `tools/port/exceptions.ts`, with the issue that tracks the fix.
- Mermaid is wrong: a patch under `tools/reference/patches/`, a diff against the pinned commit with the earlier patches applied, whose header says what it fixes ([tools/reference/README.md](../tools/reference/README.md)).
- ferrigura leaves it out on purpose: an `unsupported` entry with its reason.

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

The Ardo site in `homepage/` uses the shared Ferramenta page systems: Monografie
for the homepage, with the Monografie header and footer on every page, and the
Ferra reading layout for the documentation. Its only local stylesheet holds the
homepage's specimens, every rule under an `fgr-` class.
Its documentation routes are generated from the repository's canonical Markdown;
edit those source files rather than the ignored generated routes. The authored
entry guide lives in `homepage/content/`, and the figures of the homepage's
checks come from the coverage table of `docs/diagrams/README.md`.
Register a new top-level documentation page in the `featured` map of
`homepage/scripts/site-pages.mjs` under its navigation section, such as `guide/`.

From `homepage/`, run `pnpm install`, then `pnpm dev` for a local server.
Every Ferrigura drawing is generated from the current Rust source through
`homepage/scripts/source-renderer.mjs`. Run `pnpm sample:write` to refresh the
homepage specimens, and `pnpm comparison:write` on macOS to refresh the
side-by-side page with the published Mermaid reference too. A diagram in the
README or under `docs/` is an image, never a `mermaid` block: write its text to
`docs/images/<name>.mmd`, link `<name>.svg`, and run `pnpm docs-diagrams:write`,
which renders it in both color schemes. Commit generated
files with changes that move the output. `pnpm verify` checks the drawings
against the source, website code, rendered links and browser behavior. No
Mermaid runtime is shipped to render them in the visitor's browser. GitHub
Actions deploys the site from `main` to GitHub Pages.

## Font-input proofs

The geometry harness registers the same local fixture files in the Rust host and the reference
browser. This exercises supplied-font mode. `FERRIGURA_GEOMETRY_FONT=mono` switches both hosts to
Atkinson Hyperlegible Mono for a second physical primary. Default-output compatibility remains
covered separately by the unchanged corpus and animation snapshots.

From `tools/port`, run `node --import tsx text/registered-fonts.ts` to compare real embedded
TrueType, CFF, CFF2, variable default-instance, mixed-design, and fallback-only metrics with Chromium.
It checks advances, ink extents and line metrics and writes `target/geometry/registered-fonts`.
Run `pnpm run test:custom-font-renderers` for the custom renderers (sequence, gantt, XY chart, quadrant chart) with two supplied primary
files; it checks loaded, computed font families and design roles and writes
`target/custom-font-renderers/computed-fonts.json`. Both commands use explicit local fixtures,
including licensed test-only OTF and variable fonts; they do not fetch fonts.
