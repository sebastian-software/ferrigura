# 0015 Differential testing

**Scope:** how ferrigura is checked against the reference ([0014](./0014-upstream-reference-at-a-pin.md)), from the parse to the rendered geometry, and how its own output is pinned. It does not cover the ordinary unit tests of each crate.

## Decision

ferrigura is checked by running the same inputs through the reference and through ferrigura and comparing the results at every stage. The harness in `tools/port` runs the reference in Node.js and Chromium.

1. **Specs, ported one to one.** Every spec file of Mermaid for a diagram type gets a Rust counterpart with the same test names.
2. **Differential parse.** An exporter per diagram type turns the reference's diagram DB into the canonical model ([0008](./0008-canonical-model-and-typed-views.md)), and the two models are compared on every input: the fixtures, the probes, the string literals of Mermaid's specs, the diagrams of its documentation and the cases under `tools/port` (`port:diff <type>`). The configuration, the theme variables, the YAML front matter and the Markdown reader have runs of their own.
3. **Differential layout data.** For the unified renderer, the reference's `getData()` and ferrigura's are compared field by field (`port:diff <type>-data`).
4. **Differential layout.** Each layout engine is compared with the original on captured inputs, with the engine's own corpus in its crate ([0012](./0012-layout-engines-ported-exactly.md)).
5. **Geometry.** The reference and ferrigura's `compat` rendering ([0019](./0019-mermaid-geometry-with-compat.md)) render every fixture and probe in Chromium, and node positions and sizes, edge points and label boxes are compared, paired by their structural keys, within 0.05 px (`port:geometry <type>`). The harness registers the local fixture fonts with ferrigura. The reference runs with `htmlLabels: false` and loads the same files as web fonts.
6. **Snapshots.** ferrigura's own output for the corpus is pinned by two hashes per file in `crates/ferrigura/tests/snapshots/svg.tsv`, one for the default rendering ([0023](./0023-the-default-rendering.md)) and one for `compat`, so that any change of the output shows, also where the comparison does not look. The snapshots load the verified default faces from the checked-in fixture directory. The default rendering has no comparison with the reference; the snapshots and its own tests hold it. The hashes depend on the architecture, so CI runs the test on an arm64 runner; when that job fails, it prints the diff of the manifest its runner produces and uploads both manifests as an artifact, and they are then committed from there.

## TALA

The TALA harness uses the unmodified D2 engine at its exact Go revision.
The end-to-end check runs D2's default seed selection and compares ordered
node boxes, routes, label centers, and the SVG from the native Ferrigura
render call. A difference or unsupported case fails the check. The named
upstream test inventory checks that each mapped Go and Rust test actually
passes. The strict check also fails on missing counterparts.
[TALA parity commands](../../tools/tala-pilot/README.md).

## Why

Pixel comparison is impossible once fonts and label technique differ, and a port that is only reviewed drifts. Comparing at every stage finds a difference where it starts: a wrong number in the parse shows as a model difference, not as a shifted node three stages later. Existing specs and inputs measure progress instead of estimating it.

## Consequences

- Every comparison of layout data, layout and geometry runs on `compat`, with unchanged reference inputs ([0019](./0019-mermaid-geometry-with-compat.md)).
- The class parser and layout-data comparisons install Mermaid's sanitizer anchor hooks before the first case so the result is independent of case order. ferrigura runs these hooks on every pass.
- The harness is the repository's only JavaScript project (`tools/port`), with its own lint, format and tests ([0005](./0005-quality-gates.md)).
- A geometry run fails on a fixture outside the tolerance and on one ferrigura does not render. Fixtures that use what ferrigura leaves out (`look: handDrawn`, `layout: dagre`, scripts the fixture fonts lack) are left out by rules of the harness, each with its reason.
- The geometry runs on macOS: Chromium there keeps fractional glyph advances, as ferrigura's measurement does.

## Related

[0005](./0005-quality-gates.md), [0008](./0008-canonical-model-and-typed-views.md), [0012](./0012-layout-engines-ported-exactly.md), [0014](./0014-upstream-reference-at-a-pin.md), [canonical-model.md](../canonical-model.md).
