# 0030 The JSON diagram is a tree of boxes

**Scope:** how the JSON diagram is laid out, and why it is drawn although it is a type of Mermaid 13 only. It does not cover its syntax and its look, which [its page](../diagrams/json.md) describes.

## Decision

- **ferrigura draws the JSON diagram**, with the syntax and the settings of Mermaid 13, and with ferrigura's own look ([0023](./0023-the-default-rendering.md)).
- **It has a renderer and a layout of its own**: a tidy tree of boxes with orthogonal lines (`crates/ferrigura-render/src/json/`). It uses neither the unified renderer nor a layout engine, so the settings of ELK and TALA have no effect on it.
- **Its model is the document**, not a graph: the values with what the statements say about each of them. The boxes and lines are the renderer's.

## Why

A document is a tree whose nodes have rows, and every line starts at a row. For a tree, the best drawing can be calculated directly: the order of the document is kept, no line crosses another, and the boxes are as close to their rows as they can be. A layered engine works for graphs in general. It would search for an order that is given here, place the ports by heuristics, and take longer the larger the document is.

The type is worth having because documents are what many programs and people have at hand, and the text of the diagram is the document itself.

Weighed and not chosen: the unified renderer with ELK (a row would need a port, and the order of the ports and the boxes would have to be forced), and waiting for a port of Mermaid's own layout (it is written for Mermaid's look, whose measures ferrigura does not share).

## Consequences

- The JSON diagram adds no dependency and no engine to a program that draws only it.
- A type that draws documents of another format can use the same model and renderer.
- The parser follows Mermaid 13, unlike those of the other types, which follow Mermaid 12.4.1 but for the exceptions that their pages name.

## Related

[0012](./0012-layout-engines-ported-exactly.md), [0020](./0020-diagram-types-as-plugins.md), [0023](./0023-the-default-rendering.md), [0024](./0024-a-fixed-list-of-diagram-types.md).
