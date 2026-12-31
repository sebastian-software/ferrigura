# 0030 The JSON diagram is a tree of boxes

**Scope:** how the JSON diagram and the YAML diagram are laid out, and why they are drawn although they are types of Mermaid 13 only. It does not cover their syntax and their look, which [the page of JSON](../diagrams/json.md) and [that of YAML](../diagrams/yaml.md) describe.

## Decision

- **ferrigura draws the JSON diagram and the YAML diagram**, with the syntax and the settings of Mermaid 13, and with ferrigura's own look ([0023](./0023-the-default-rendering.md)).
- **They share a renderer and a layout of their own**: a tidy tree of boxes with orthogonal lines (`crates/ferrigura-render/src/json/`). It uses neither the unified renderer nor a layout engine, so the settings of ELK and TALA have no effect on them.
- **Their model is the document**, not a graph: the values with what the statements say about each of them. The boxes and lines are the renderer's.
- **The aliases of a YAML document do not take part in the layout of the boxes.** Their lines are routed afterwards, in the room between the boxes. All aliases of a value share a line.

## Why

A document is a tree whose nodes have rows, and every line starts at a row. For a tree, the best drawing can be calculated directly: the order of the document is kept, no line crosses another, and the boxes are as close to their rows as they can be. A layered engine works for graphs in general. It would search for an order that is given here, place the ports by heuristics, and take longer the larger the document is.

The types are worth having because documents are what many programs and people have at hand, and the text of the diagram is the document itself.

An alias makes the document a graph, but its order and its nesting are still those of the text. With the boxes at the places that the tree gives them, a document looks the same with an alias and without it. One line for all aliases of a value keeps a document readable in which twenty services use the same defaults, where twenty lines would arrive at one box.

Weighed and not chosen: the unified renderer with ELK (a row would need a port, and the order of the ports and the boxes would have to be forced), and waiting for a port of Mermaid's own layout (it is written for Mermaid's look, whose measures ferrigura does not share). For the aliases, a line of its own for each, as in Mermaid.

## Consequences

- The two diagrams add no dependency and no engine to a program that draws only them.
- A type that draws documents of another format can use the same model and renderer.
- The lines of a tree never cross. A line of an alias can cross other lines, and never runs through a box.
- The parsers follow Mermaid 13, unlike those of the other types, which follow Mermaid 12.4.1 but for the exceptions that their pages name.

## Related

[0012](./0012-layout-engines-ported-exactly.md), [0020](./0020-diagram-types-as-plugins.md), [0023](./0023-the-default-rendering.md), [0024](./0024-a-fixed-list-of-diagram-types.md).
