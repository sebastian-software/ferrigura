# 0015 Verification and snapshots

**Scope:** how ferrigura verifies its parsers, layout engines, font measurement, and rendered SVG output. It does not cover the ordinary unit tests of each crate.

## Decision

ferrigura verifies each layer independently in Rust and in targeted browser checks (`tools/port`).

1. **Ported specs and parser tests.** Every supported diagram type carries Rust parser and model tests covering Mermaid syntax, front matter, directives, configuration, theme variables, YAML, and Markdown.
2. **Mermaid's conformance suite.** The texts of Mermaid's own suite for the supported types are committed with Mermaid's verdict on each (`crates/ferrigura-syntax/tests/corpus/mermaid.json`), and the parsers must accept and reject what Mermaid does. Texts on which ferrigura differs are listed under their reasons, and the list is checked exactly.
3. **Captured layout and math corpora.** Each ported engine (`ferrigura-elk`, `ferrigura-cose`, `ferrigura-path`, `ferrigura-jsmath`, `ferrigura-text`) is checked against its committed input/output corpus in its crate ([0012](./0012-layout-engines-ported-exactly.md)).
4. **Browser font checks.** Chromium on macOS verifies registered font metrics, placeholder fallback, supplied font families across custom renderers, and host font aliases against ferrigura's Rust text engine.
5. **Visual regression.** Pull requests render the visual corpus (`tools/port/visual/corpus.txt`) with the base and proposed CLI in Chromium and report exact pixel differences.
6. **Snapshots.** ferrigura's own output for the full corpus (`e2e/diagrams/` and `tools/port/geometry/probes/`) is pinned by hashes in `crates/ferrigura/tests/snapshots/svg.tsv`, so that any change of the output shows. The snapshots load the verified default faces from the checked-in fixture directory. The hashes depend on the architecture, so CI runs the test on an arm64 runner; when that job fails, it prints the diff of the manifest its runner produces and uploads both manifests as an artifact, and they are then committed from there.

## TALA

The TALA harness uses the unmodified D2 engine at its exact Go revision.
The end-to-end check runs D2's default seed selection and compares ordered
node boxes, routes, label centers, and the SVG from the native Ferrigura
render call. A difference or unsupported case fails the check. The named
upstream test inventory checks that each mapped Go and Rust test actually
passes. The strict check also fails on missing counterparts.
[TALA parity commands](../../tools/tala-pilot/README.md).

## Why

Self-contained Rust specs, fixed engine corpora, snapshots, browser font proofs, and pixel diffs catch regressions directly without maintaining an external Mermaid checkout or upstream patch set.

## Consequences

- `tools/port` holds the repository's lint, format, browser font checks, native replay comparisons, visual regression tooling, and corpus generators ([0005](./0005-quality-gates.md)).
- The browser font checks run on macOS: Chromium there keeps fractional glyph advances, as ferrigura's measurement does.
- Output changes update `crates/ferrigura/tests/snapshots/svg.tsv` in the same commit with an explanation.

## Related

[0005](./0005-quality-gates.md), [0008](./0008-canonical-model-and-typed-views.md), [0012](./0012-layout-engines-ported-exactly.md), [canonical-model.md](../canonical-model.md).
