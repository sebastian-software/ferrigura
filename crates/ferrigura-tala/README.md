# ferrigura-tala

A native Rust port of D2's TALA layout engine. Ferrigura uses it for Mermaid
flowcharts when a render selects TALA. The layout path runs the source stages
with TALA's default seeds and returns measured node placement, edge routes,
and labels to the renderer.

The measured adapter supports nested subgraphs, labeled edges, parallel
connections, cycles, and self-loops. It accepts rectangles, rounded
rectangles, diamonds, circles, stadiums, cylinders, hexagons, and tables.
Ferrigura's flowchart adapter passes every other Mermaid shape as one of these,
most as its bounding box, and ends the routes on the drawn outline.
The measured input limits are 10,000 nodes and 50,000 edges. Individual stages
also bound their work and output geometry.

Use `ferrigura::Renderer::render_with_engine` for Mermaid input or
`ferrigura_tala::layout` for an already measured graph.
[Layout engine guide](https://github.com/sebastian-software/ferrigura/blob/main/docs/layout-engines.md)

The Go reference and stage replay instructions are in the
[development harness](https://github.com/sebastian-software/ferrigura/blob/main/tools/tala-pilot/README.md). The source pin,
attribution, and file map are in [NOTICE.md](https://github.com/sebastian-software/ferrigura/blob/main/crates/ferrigura-tala/NOTICE.md).
The TALA port uses [MPL-2.0](https://github.com/sebastian-software/ferrigura/blob/main/crates/ferrigura-tala/LICENSE). Its Go-compatible random source uses
[BSD-3-Clause](https://github.com/sebastian-software/ferrigura/blob/main/crates/ferrigura-tala/LICENSE-GO). The authored CSS alpha parser includes code under
the [MIT license](https://github.com/sebastian-software/ferrigura/blob/main/crates/ferrigura-tala/LICENSE-CSSCOLORPARSER).
