# Repository tooling (`tools/port`)

This package holds ferrigura's repository-wide lint and formatting setup, browser font verification checks, native replay comparisons, visual regression tooling, and corpus probe scripts ([0015](../../docs/decisions/0015-differential-testing.md)).

## Setup

Run commands with `pnpm -C tools/port …` from the repository root, or from inside `tools/port`:

```bash
pnpm -C tools/port install
pnpm -C tools/port exec playwright install chromium
```

`pnpm -C tools/port install` installs the git pre-commit hook (`tools/port/.husky`), which runs `oxlint` and `oxfmt` on staged files.

## Scripts

- `pnpm -C tools/port run lint` — runs `tsc --noEmit`, `format:check`, and `oxlint`.
- `pnpm -C tools/port run lint:fix` — formats and auto-fixes lint issues.
- `pnpm -C tools/port run format` / `format:check` — runs `oxfmt` via `format.ts` across the repository.
- `pnpm -C tools/port test` — runs unit tests for bundled font coverage, native replay comparison, package README link checks, and release workflow invariants.
- `pnpm -C tools/port exec tsx text/registered-fonts.ts` — checks registered TrueType, CFF, CFF2, variable default-instance, and fallback metrics against Chromium.
- `pnpm -C tools/port run test:placeholder-coverage` — checks entity placeholder coverage and browser fallback.
- `pnpm -C tools/port run test:custom-font-renderers` — verifies supplied font families and design roles in Chromium across custom renderers.
- `pnpm -C tools/port run test:font-alias-browser` — verifies embedded fonts against host font aliases in Chromium.
- `pnpm -C tools/port port:text-fixture` — regenerates `crates/ferrigura-text/tests/fixtures/chromium.json` in Chromium (`--check` verifies without writing).
- `pnpm -C tools/port port:cut-fonts` — cuts font faces into `crates/ferrigura-text/tests/fixtures/defaults/fonts`.
- `pnpm -C tools/port port:jsmath` — probes `ferrigura-jsmath` against V8 `Math`.
- `pnpm -C tools/port port:path-bounds` — regenerates `crates/ferrigura-path/tests/corpus/paths.json` from Chromium's `getBBox()`.
- `pnpm -C tools/port port:mermaid-corpus <Mermaid checkout>` — regenerates `crates/ferrigura-syntax/tests/corpus/mermaid.json` from the conformance suite of a Mermaid checkout.
- `pnpm -C tools/port port:compare-bench` — benchmarks ferrigura, Pele, and Mermaid on the `pr-check` fixtures.

## Other directories

- `visual/` — pixel-level visual regression comparison between base and proposed CLI builds (`visual/README.md`).
- `geometry/probes/` — `.mmd` probe fixtures rendered by `crates/ferrigura`'s snapshot, well-formedness, robustness, and accessibility tests.
- `fonts/` — bundled font cmap helpers, face cutting, and the font catalog browser verification script (`catalog-browser.mjs`).
- `crates/elk/` and `crates/cose/` — seeded graph/mindmap generators for `ferrigura-elk` and `ferrigura-cose` corpus tests.
