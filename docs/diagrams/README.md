# Diagram types

ferrigura draws twelve diagram types of Mermaid: ten types of Mermaid 12.4.1 and the JSON and YAML diagrams of Mermaid 13 ([0024](../decisions/0024-a-fixed-list-of-diagram-types.md)). The table lists their keywords, layout engines and verified coverage. Each type's page explains the settings it reads, its deliberate differences from Mermaid and its known gaps. Text of another Mermaid diagram type gives an error that names the type and lists the supported types.

A diagram type is a module inside the crates, not a crate of its own ([ARCHITECTURE.md](../ARCHITECTURE.md)). Flowchart, class, state and ER share the unified renderer, and mindmap builds on it; the other types have a renderer of their own. The layout engines are those of [0012](../decisions/0012-layout-engines-ported-exactly.md). What porting taught across several types is in [LEARNINGS.md](../LEARNINGS.md).

## Coverage

| Type                                | Keywords                                                                         | Layout                                 | Specs                    | Parse                            |
| ----------------------------------- | -------------------------------------------------------------------------------- | -------------------------------------- | ------------------------ | -------------------------------- |
| [flowchart](./flowchart.md)         | `flowchart`, `flowchart-elk`, `graph`                                            | ELK Layered                            | 1094 / 1124 (30 ignored) | 860 inputs as Mermaid reads them |
| [state](./state.md)                 | `stateDiagram`, `stateDiagram-v2`                                                | ELK Layered                            | 120 / 124 (4 ignored)    | 396 inputs as Mermaid reads them |
| [class](./class.md)                 | `classDiagram`, `classDiagram-v2`                                                | ELK Layered                            | 243 / 250 (7 ignored)    | 345 inputs as Mermaid reads them |
| [er](./er.md)                       | `erDiagram`                                                                      | ELK Layered                            | 657 / 660 (3 ignored)    | 760 inputs as Mermaid reads them |
| [mindmap](./mindmap.md)             | `mindmap`                                                                        | cose-bilkent; tidy tree                | 41 / 41                  | 260 inputs as Mermaid reads them |
| [sequence](./sequence.md)           | `sequenceDiagram`                                                                | Own                                    | 214 / 218 (4 ignored)    | 443 inputs as Mermaid reads them |
| [gantt](./gantt.md)                 | `gantt`                                                                          | Own, on d3's time scale                | 80 / 82 (2 ignored)      | 133 inputs as Mermaid reads them |
| [json](./json.md)                   | `json`, `json-beta`                                                              | Own                                    | 15 / 15                  | —                                |
| [yaml](./yaml.md) | `yaml`, `yaml-beta` | Own | 13 / 13 | — |
| [xychart](./xychart.md)             | `xychart`, `xychart-beta`                                                        | Own                                    | 65 / 65                  | 209 inputs as Mermaid reads them |
| [pie](./pie.md)                     | `pie`                                                                            | Own, on d3's arcs                      | 27 / 29 (2 ignored)      | 104 inputs as Mermaid reads them |
| [quadrant](./quadrant.md)           | `quadrantChart`                                                                  | Own                                    | 28 / 29 (1 ignored)      | 340 inputs as Mermaid reads them |

## Reading the coverage

**Specs** counts the Rust tests ported from Mermaid's own spec files for each type, passing over all, with ignored tests carrying `#[ignore = "port: <reason>"]` when they cover out-of-scope features ([0005](../decisions/0005-quality-gates.md)). **Parse** counts the inputs, from Mermaid's tests, its documentation examples and project fixtures, that the type's parser reads into the same structure as Mermaid 12.4.1 or rejects as Mermaid does; the ported specs keep that agreement. Mermaid 12 has no JSON and no YAML diagram, so their parsers are compared with the specs of Mermaid 13 alone. The drawing is ferrigura's own and differs from Mermaid's on purpose ([0023](../decisions/0023-the-default-rendering.md)): the engine corpora, the browser font checks, visual regression and the snapshots check it ([0015](../decisions/0015-differential-testing.md)).

## Version of Mermaid

The parsers are ports of the grammars of Mermaid 12.4.1, and those of the JSON and the YAML diagram of the ones of Mermaid 13. Where Mermaid 13 reads a text differently, ferrigura follows it for label text ([0028](../decisions/0028-label-text-as-mermaid-13-reads-it.md)) and for the syntax that a type's page names. A test compares the parsers with the conformance suite of Mermaid 13.0.0: ferrigura accepts and rejects its 4,814 texts of the ten types of Mermaid 12 as Mermaid does, except for the 57 [known differences](../../crates/ferrigura-syntax/tests/corpus/known-differences.json), which are listed under their reasons. Most of them are XY charts without a plot, which ferrigura rejects when it draws them. The variants that Mermaid's suite builds in code from these texts are not part of the comparison.

## Fonts

For text outside the registered faces, the [font tests](../../crates/ferrigura/tests/fonts.rs)
check fallback selection. A viewer can substitute a different glyph when the fallback chain
runs out.

## Warnings

`Renderer::diagram_warnings` reports what a text sets without an effect on its drawing, and the command line prints it on standard error:

- click callbacks, which an SVG does not run;
- edge curves (`curve`, `linkStyle … interpolate`), since the layout decides how an edge bends;
- layouts, layout algorithms of a subgraph, and themes that ferrigura does not have;
- a `layout` in the section of a diagram type while the top level has none;
- icons: a mindmap's are not drawn, a flowchart's are placeholders, and an actor's `@icon` needs the security level `loose` or `sandbox`;
- `scale` and `hide empty description` in a state diagram, and the parent end `u` of an ER relationship;
- settings that only the host can make: `look`, `htmlLabels` and the like, and the keys that the site lists in `secure`;
- a style for a flowchart node that no other statement names;
- what an [embedded diagram](./flowchart.md#embedded-diagrams) sets beyond the sections of the diagram types, since the rest comes from the diagram around it. Its other warnings are reported with those of the diagram around it.
