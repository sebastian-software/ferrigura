# Diagram types

ferrigura draws ten diagram types of Mermaid 12.4.1 ([0024](../decisions/0024-a-fixed-list-of-diagram-types.md)). The table lists their keywords, layout engines and coverage against the [pinned reference](../decisions/0014-upstream-reference-at-a-pin.md). Each type's page explains the settings it reads, its deliberate differences from Mermaid and its known gaps. Text of another Mermaid diagram type gives an error that names the type and lists the supported types.

A diagram type is a module inside the crates, not a crate of its own ([ARCHITECTURE.md](../ARCHITECTURE.md)). Flowchart, class, state and ER share the unified renderer, and mindmap builds on it; the other types have a renderer of their own. The layout engines are those of [0012](../decisions/0012-layout-engines-ported-exactly.md). What porting taught across several types is in [LEARNINGS.md](../LEARNINGS.md).

## Coverage

| Type                                | Keywords                                                                         | Layout                                 | Specs                    | Differential parse        | Layout data               | Geometry                                      |
| ----------------------------------- | -------------------------------------------------------------------------------- | -------------------------------------- | ------------------------ | ------------------------- | ------------------------- | --------------------------------------------- |
| [flowchart](./flowchart.md)         | `flowchart`, `flowchart-elk`, `graph`                                            | ELK Layered                            | 1070 / 1100 (30 ignored) | 860 inputs, no difference | 860 inputs, no difference | 313 of 313 within tolerance (54 not compared) |
| [state](./state.md)                 | `stateDiagram`, `stateDiagram-v2`                                                | ELK Layered                            | 120 / 124 (4 ignored) | 396 inputs, no difference | 396 inputs, no difference | 140 of 140 within tolerance (5 not compared) |
| [class](./class.md)                 | `classDiagram`, `classDiagram-v2`                                                | ELK Layered                            | 243 / 250 (7 ignored) | 345 inputs, no difference | 345 inputs, no difference | 180 of 180 within tolerance (67 not compared) |
| [er](./er.md)                       | `erDiagram`                                                                      | ELK Layered                            | 657 / 660 (3 ignored) | 760 inputs, no difference | 760 inputs, no difference | 159 of 159 within tolerance (47 not compared) |
| [mindmap](./mindmap.md)             | `mindmap`                                                                        | cose-bilkent; tidy tree                | 41 / 41 | 260 inputs, no difference | —                         | 56 of 56 within tolerance (1 not compared) |
| [sequence](./sequence.md)           | `sequenceDiagram`                                                                | Own                                    | 212 / 216 (4 ignored) | 443 inputs, no difference | —                         | 193 of 193 within tolerance |
| [gantt](./gantt.md)                 | `gantt`                                                                          | Own, on d3's time scale                | 80 / 82 (2 ignored) | 133 inputs, no difference | —                         | 52 of 52 within tolerance |
| [xychart](./xychart.md)             | `xychart`, `xychart-beta`                                                        | Own                                    | 65 / 65 | 209 inputs, no difference | —                         | 47 of 47 within tolerance |
| [pie](./pie.md)                     | `pie`                                                                            | Own, on d3's arcs                      | 27 / 29 (2 ignored) | 104 inputs, no difference | —                         | 24 of 24 within tolerance |
| [quadrant](./quadrant.md)           | `quadrantChart`                                                                  | Own                                    | 28 / 29 (1 ignored) | 340 inputs, no difference | —                         | 30 of 30 within tolerance |

## Reading the coverage

The comparisons cover different stages. A matching parse does not guarantee identical layout,
and matching geometry does not compare CSS spelling or browser interaction. Only `compat` is
measured against Mermaid. A fixture omitted from a geometry run is outside that measurement.

The shared [YAML cases](../../tools/port/yaml-cases.ts) include mappings without a key, such as
`: a`. Both readers reject these. The [configuration cases](../../tools/port/config-cases.ts)
check how host settings, front matter, and directives combine. The [parser cases](../../tools/port/cases.ts)
also cover directives without a detected type. See the [exceptions](../../tools/port/exceptions.ts)
for intentional resource limits and the [reference policy](../decisions/0014-upstream-reference-at-a-pin.md)
for how the checks distinguish an unsupported input from a tracked bug.

Each column is one of the checks of [0015](../decisions/0015-differential-testing.md), run against the reference. **Specs** counts the tests ported from Mermaid's own spec files for the type, passing over all, with the ignored ones named: an ignored spec carries `#[ignore = "port: <reason>"]`, for example because it tests what ferrigura leaves out on purpose ([0005](../decisions/0005-quality-gates.md)). **Differential parse** is the number of inputs, the fixtures, the probes, the string literals of Mermaid's specs, the diagrams of its documentation and the cases of the harness, whose canonical models agree with the reference's, or which both sides reject; an input that differs only through a named exception is counted as agreeing, and the run fails on any other difference ([0014](../decisions/0014-upstream-reference-at-a-pin.md)). **Layout data** compares `getData()` field by field for the types on the unified renderer that have such a run. **Geometry** is the number of fixtures and probes, drawn by both sides in Chromium, whose boxes, positions, edge points and texts agree within 0.05 px, out of those both sides draw; "not compared" are the cases the harness excludes, including unsupported layouts, `look: handDrawn`, scripts that no fixture face covers, and inputs on which the reference itself fails. A dash means the type has no run of that kind, because it does not use the unified renderer; the layout engines have corpora of their own ([LEARNINGS.md](../LEARNINGS.md#the-layout-engines)). For flowchart, the geometry run also checks that the graph given to ELK matches the reference's for every compared fixture. The cells of Specs, Differential parse, Layout data and Geometry are rewritten by `pnpm -C tools/port port:status`, which counts the specs with `cargo test` and reads the summaries of the last differential and geometry runs; a cell whose summary the checkout lacks keeps what it says. Geometry runs on pushes to `main` and pull requests labeled `ci:macos`. After all ten geometry runs, the macOS CI job runs `pnpm -C tools/port port:status --check-geometry`. It fails if any report is missing or a geometry cell differs from the run.

For text outside the registered faces, the [font tests](../../crates/ferrigura/tests/fonts.rs)
check fallback selection. A viewer can substitute a different glyph when the fallback chain
runs out. [#45](https://github.com/sebastian-software/ferrigura/issues/45) tracks the missing-glyph
behavior, and [#52](https://github.com/sebastian-software/ferrigura/issues/52) tracks the
second-font comparisons.
