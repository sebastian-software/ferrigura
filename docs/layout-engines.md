# Choose a layout engine

A layout engine places a flowchart’s nodes and routes its connections. The CLI and npm package automatically compare layouts for small feedback loops. Rust callers get the same behavior with the `tala` feature. ELK Layered handles other flowcharts, class diagrams, state diagrams and entity relationship diagrams. The other types keep their own layouts.

Choose TALA when a group-heavy or cyclic diagram needs to fit a narrow column. In Library Architecture, TALA uses fewer turns and less width. ELK keeps the drawing shallower and its routes shorter. In the publishing workflow, ELK also uses fewer turns. In the denser Service Mesh, TALA shortens the routes, and ELK has fewer crossings. Compare the drawings and their measurements side by side. [ELK and TALA comparison](https://ferrigura.dev/comparisons/elk-and-tala/)

## Automatic selection

Ferrigura tries TALA when all four to eight rectangular steps can reach one another by following ordinary `-->` arrows. The flowchart must have no groups, self-loops or edge labels and at most two more links than steps. A loop with an odd number of links cannot fit this grid and skips the search. Ferrigura keeps TALA when it can draw a compact grid with shorter total routes than a bent ELK drawing. Otherwise it keeps ELK. An engine selected on the render call, a Mermaid `layout` setting or a `flowchart-elk` header skips this comparison.

In the default look, a loop of four, six or eight steps can follow the order in which the source introduces them. Each step must lead to the next, and the last must lead back to the first. ELK favors a single line. Ferrigura gives TALA two rows for horizontal layouts or two columns for vertical layouts. A second arrow back to the start can turn twice between them. See [the delivery cycle](https://ferrigura.dev/comparisons/feedback-loops/).

Comparing layouts costs more time than running ELK alone. Select `elk` to skip the extra work, or `tala` to use TALA beyond these small cycles.

## Layout in the document

Mermaid's top-level `layout` setting can come from front matter
(`config.layout`), an init directive or the site configuration. The
document's value overrides the site's. Without an engine on the render call,
a flowchart's setting selects the engine:

| `layout`                    | Flowchart                                                    |
| --------------------------- | ------------------------------------------------------------ |
| not set                     | ELK, or TALA through the automatic selection in a TALA build |
| `tala`                      | TALA in a TALA build, ELK when TALA declines or is absent    |
| `elk`, `dagre` or any other | ELK Layered                                                  |

A `flowchart-elk` header draws with ELK whatever the setting says. A
`layout: tala` from the document or the site configuration is a preference,
since a document is often written for Mermaid: when TALA declines the
measured graph, because it exceeds TALA's work limits, such as 10,000 nodes,
or TALA reports a graph it cannot lay out, the flowchart is drawn with ELK as
if no layout were named, without the automatic comparison. The fallback
reports no warning. Any other
TALA failure, such as an invalid measured graph or an internal invariant,
stays a render error. A TALA request on the render call returns every one of
these errors. Class, state and entity relationship diagrams lay out any
`layout` name, `tala` included, with ELK Layered. Mindmaps use ELK for `elk`
and `elk.*`, the tidy tree for `tidy-tree`, and cose-bilkent for any other
name.

## Select TALA

The CLI and the npm package include TALA. Rust
library consumers enable the `tala` Cargo feature. TALA lays out Mermaid flowcharts with nested subgraphs,
labeled edges, parallel connections, cycles, and self-loops, and with every
node shape a flowchart can name. Rectangles, diamonds, circles, stadiums,
cylinders, and hexagons use TALA's own connection points. TALA lays out
ellipses as ovals and the other shapes as their bounding boxes, the round ones
as circles. Ferrigura then
ends each connection on the outline it draws. When TALA reserves more room for
a node's connections, Ferrigura draws the shape larger at its own proportions.
Small symbols, such as junctions, start and stop circles, anchors, choices, and
fork bars, icons and images, and the BPMN events, gateways and data shapes keep
their size. The measured graph can contain
up to 10,000 nodes and 50,000 edges, subject to the host's limits and TALA's
per-stage work budgets. TALA's own router decides which connections run
together, and in the default look a line that alike connections share is drawn
once, as for the [merged edges](./diagrams/flowchart.md#merged-edges) of ELK. [TALA crate reference](../crates/ferrigura-tala/README.md)

TALA treats the flowchart's direction as a preference. It weighs the
direction against route length and turns when it places the nodes, so some
connections can run across the declared direction. A subgraph without a
`direction` of its own follows its nearest enclosing direction, as it does
with ELK.

Select the engine on each render, or name it in the Mermaid document. The
engine selected on the render call takes precedence over the document.
Ferrigura applies its built-in design automatically, using the same fonts,
theme, and SVG renderer with either engine.

A TALA request on the render call returns a render error for another diagram
type, a graph TALA cannot lay out, unavailable features, or exhausted layout
work. A document's `layout: tala` draws a flowchart that TALA cannot lay out
with ELK instead. The CLI and Node.js release builds also report an
internal TALA invariant failure as a render error. The caller can retry
with a different engine.

## Pin nodes

With TALA, a flowchart node can be pinned to a position: `A@{ x: 40, y: 120 }` in the diagram, or `tala.pins` in the configuration (`pins: { A: { x: 40, y: 120 } }`). `x` and `y` are integer pixels, at most 1,000,000,000 either way, and may be negative. They name the top-left corner of the node's box: in diagram coordinates for a node outside every group, and relative to the group for a node inside one (the group's corner, plus 60 of padding, plus the pin). A node's own pin wins over the configured one. A pin of a group, of an id that is not a node, or with an `x` or `y` that is not an integer, pins nothing. TALA lays the other nodes out around the pinned ones, and Ferrigura keeps every node where TALA puts it. ELK places no pins, so automatic selection keeps ELK for a diagram with pins.

## Render time

TALA evaluates three layout seeds per render. Nested subgraphs and the edges
between them can add substantial placement and routing work. These examples
show median render times on a reused renderer in a release build on an Apple
M1 Ultra.

| Flowchart                            |      TALA |     ELK |
| ------------------------------------ | --------: | ------: |
| Two nodes and one edge               |    5.2 ms | 0.08 ms |
| 50 nodes across 15 nested subgraphs  |    274 ms |  2.8 ms |
| 100 nodes across 15 nested subgraphs | 1.0–2.1 s |  4.6 ms |

The larger examples split a chain into subgraphs of five or ten nodes, so
placement works on smaller groups of nodes. A flat flowchart can hit a
placement work limit with fewer total nodes. The range for the 100-node
example spans three runs. [Benchmark method](../tools/tala-pilot/README.md#benchmark-a-release-build)

## Rust

Add the library with the Cargo feature enabled. The Rust example reads [verified default fonts](./fonts.md) from the cache or `FERRIGURA_FONT_DIR`. Render once with the CLI to populate an empty cache.

```sh
cargo add ferrigura --features tala
```

```rust
use ferrigura::{LayoutEngine, RenderOptions, Renderer, Value};

let renderer = Renderer::new(&Value::empty_object());
let svg = renderer.render_with_engine(
    "flowchart TB\n  Queue[Retry queue] -->|retry job| Queue",
    &RenderOptions::default(),
    LayoutEngine::Tala,
)?;
# Ok::<(), ferrigura::Error>(())
```

## Command line

Install the CLI and select the engine when rendering.

```sh
cargo install --locked ferrigura-cli
printf 'flowchart TB\n  Queue[Retry queue] -->|retry job| Queue\n' |
  ferrigura --layout-engine tala
```

Use `cargo install --locked --no-default-features ferrigura-cli` for a CLI build
that omits TALA.

## Node.js

Install the published facade with optional dependencies enabled, then import
`render`.

```sh
npm install @ferrigura/core
```

```js
import { render } from '@ferrigura/core';

const svg = render('flowchart TB\n  Queue[Retry queue] -->|retry job| Queue', undefined, {
  layoutEngine: 'tala',
});
console.log(svg);
```

## Licenses

Ferrigura’s core is MIT-licensed. ELK Layered uses Eclipse Public License 2.0.
The Rust port of D2’s TALA from Terrastruct uses Mozilla Public License 2.0.
`ferrigura --licenses` and the npm packages’ `NOTICE.md` include the separate
notices and link to the TALA source revision used by the release.
[ELK source notice](../crates/ferrigura-elk/NOTICE.md) · [TALA source notice for v0.11.0 and upstream pin](https://github.com/sebastian-software/ferrigura/blob/cefdaee768a982f883dc1dd0f87c9f5d652b4f7f/crates/ferrigura-tala/NOTICE.md)
