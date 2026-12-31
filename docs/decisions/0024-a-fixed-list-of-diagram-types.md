# 0024 A fixed list of diagram types

**Scope:** which of Mermaid's diagram types ferrigura draws and what it does with the text of any other type. It does not cover how a type is parsed, laid out or drawn, which the type's page under [diagrams/](../diagrams/README.md) and the other records describe, nor which parts of a supported type's syntax ferrigura leaves out on purpose.

## Decision

ferrigura draws twelve diagram types, in three groups:

| Group  | Types                                | Drawn by                                                                                                                                                      |
| ------ | ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Graphs | flowchart, state, class, ER          | The unified renderer and ELK Layered, with the default rendering's measures and placement around ELK                                                          |
| Single | mindmap, sequence, gantt, JSON, YAML | The mindmap on the unified shapes with ferrigura's tree layout and cose-bilkent fallback; the others by renderers of their own, JSON and YAML by the same one |
| Charts | XY chart, pie, quadrant chart        | Renderers of their own                                                                                                                                        |

- **Each supported type has a parser, renderer and checks.** The default rendering uses ferrigura's own look ([0023](./0023-the-default-rendering.md)). The [diagram reference](../diagrams/README.md) records the coverage for each type, including known gaps. The snapshots pin output bytes on Linux arm64 ([0018](./0018-deterministic-output.md)).
- **The list is in one place.** `DiagramType` of `ferrigura-syntax` has one variant per supported type, and `DiagramType::ALL` lists them in the order of the groups. The facade registers one plugin for each ([0020](./0020-diagram-types-as-plugins.md)), the Node addon has one feature for each, and the error below lists them from `ALL`.
- **A text of another type gets an error that names it.** The headers of Mermaid's other diagram types are detected (`ferrigura-syntax`, `unsupported.rs`), and such a text is refused with `Error::Unsupported`: "ferrigura does not draw sankey diagrams; it draws flowchart, state, class, ER, mindmap, sequence, gantt, JSON, YAML, XY chart, pie and quadrant chart diagrams". The CLI reports it and exits with 1, the Node addon throws it. A text whose header no detector takes is a parse error. The detection of those headers stays; nothing else of those types is in the code.

## Why

A fixed list lets ferrigura maintain each parser and renderer, exercise changes to shared code, and publish the scope of its checks. Each type needs its own corpus and specs, and some need their own layout engine.

A clear error is better than a confusing one: a text of a type ferrigura does not draw is valid Mermaid, so a parse error would blame the text. Naming the type and the list tells the user what ferrigura does instead.

Weighed and not chosen: keeping every type and marking some experimental (the promise would differ per type, and the shared code would still carry them), cargo features per type on the library (a larger build matrix for the same effect as the plugins of [0020](./0020-diagram-types-as-plugins.md)), and falling back to a parse error for the other types (it hides that the text is valid).

## Consequences

- Adding a type is a decision of its own: it comes with its parser, its renderer, its corpus, its specs and its snapshot coverage, and it extends `DiagramType`, `ALL`, the plugins and the addon features; its header leaves the table of `unsupported.rs`.
- `DiagramType` is the public list of the facade ([0022](./0022-stable-public-api.md)); the error's wording may improve within a major version, its variant does not change.
- The corpus under `e2e/` holds fixtures of these types only, and the snapshot manifest one line per fixture.
- A shape of the unified renderer stays only while a supported type can reach it. A flowchart can name a shape whose name is lowercase and has no `_`, so `composite` stays and draws what a flowchart node gives it; the shapes that only the nodes of other types carried (`requirementBox`, `block_arrow`, the use case shapes, `kanbanItem`) are gone.

## Related

[0012](./0012-layout-engines-ported-exactly.md), [0015](./0015-differential-testing.md), [0020](./0020-diagram-types-as-plugins.md), [0022](./0022-stable-public-api.md), [0023](./0023-the-default-rendering.md), [0030](./0030-the-json-diagram-is-a-tree-of-boxes.md), [diagrams/](../diagrams/README.md).
