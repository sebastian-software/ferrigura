# 0002 Glossary

**Scope:** the terms that code, tests and documentation use for ferrigura's domain, and the words to avoid for them. It does not cover the names of Mermaid's syntax and configuration, which keep Mermaid's meaning, or general Rust and TypeScript vocabulary.

## Decision

These terms mean exactly what is written here, everywhere in the repository.

### Diagrams

**Diagram type**:
One kind of diagram with its own syntax, such as flowchart, sequence or gantt, identified by the keyword that starts the text. ferrigura draws [eleven types](./0024-a-fixed-list-of-diagram-types.md), with coverage and known gaps listed in the [diagram reference](../diagrams/README.md).
_Avoid_: chart, diagram kind, family

**Detector**:
The check that decides from the start of the text which diagram type it is.

**Diagram DB**:
The in-memory model that Mermaid's parser fills while parsing one diagram: nodes, edges, styles and settings.
_Avoid_: store, state

**Look**:
The stroke and shape style of a diagram (`classic`, `neo`, `handDrawn`), independent of its colors.

**Theme**:
A set of color tokens that decides how a diagram is colored.
_Avoid_: skin, palette (for the whole set)

**Unified renderer**:
The renderer that flowchart, class, state and ER share, and that the mindmap builds on: the port of Mermaid's `rendering-util`, with its shapes, clusters, edges and layout algorithms (`ferrigura-render`, `src/unified`).

**Default rendering**:
Ferrigura's rendering for every diagram type: hairline outlines, color by a node's role, rounded corners and soft shadows, roomier nodes, spacings and group paddings, and dedicated layouts for sequence diagrams and mindmaps, laid out by the ported layout engines ([0023](./0023-the-default-rendering.md)).
_Avoid_: optimized or adaptive mode; theme or look (a theme sets colors, a look is Mermaid's `look` configuration)

**Role**:
What a node or a part stands for in the default rendering, read from its shape and its diagram type: `terminal`, `decision` or `data` in a flowchart, for example. A role gives it its color ([0023](./0023-the-default-rendering.md)).

**Embedded diagram**:
A diagram that a flowchart or a state diagram draws in one of its nodes ([0029](./0029-embedded-diagrams.md)).
_Avoid_: inner diagram, subdiagram, child

**Block**:
The statement `mermaid <id>["Title"] { … }` that holds the text of an embedded diagram. A folded block (`view: collapsed`) shows only the title and the type.

**Host diagram**:
The flowchart or the state diagram around a block, `host` in the code of the blocks. Everywhere else, the host is the program that calls ferrigura.

**Panel**:
The opaque ground on which an embedded diagram stands inside the frame of its node.

**Draw animation**:
A one-time reveal of a diagram's nodes, connections, bars, or sectors, following a drawing order.
It is separate from a moving-dash animation on an already visible edge ([0021](./0021-optional-svg-draw-animation.md)).

**Animation speed**:
A multiplier of the average velocity along a drawn path, bar, or arc. Each
element eases in and out independently. Longer elements take
proportionally longer; speed does not specify the duration of the whole diagram.

### Verification

**Canonical model**:
The versioned JSON form of a parsed diagram that ferrigura produces from a diagram DB ([0008](./0008-canonical-model-and-typed-views.md), [canonical-model.md](../canonical-model.md)).

**Fixture**:
A `.mmd` file under `e2e/diagrams/` with one diagram and its front matter, which the tests and snapshots render.

**Probe**:
A `.mmd` file under `tools/port/geometry/probes/<type>/` that exercises what the fixtures miss; the snapshot and well-formedness suites render it like a fixture.

**Corpus**:
The inputs a suite reads: the fixtures and probes, or, for a layout crate, the captured inputs and outputs under its `tests/corpus`.

**Snapshot**:
The hash of ferrigura's own output for one fixture, kept in `crates/ferrigura/tests/snapshots/svg.tsv` so that any change of the output shows.

## Why

The port runs between two codebases, Mermaid's and ferrigura's, and the same word can name different things on the two sides. Fixed terms keep comments, tests and reviews unambiguous.

## Consequences

- A new term that the code starts to use is added here in the same change.
- Code identifiers follow these terms where they name these concepts.

## Related

[0001](./0001-us-english.md).
