# ferrigura-tala

A native Rust port of D2's TALA layout engine. Ferrigura uses it for Mermaid
flowcharts when a render selects TALA. The layout path runs the source stages
with TALA's default seeds and returns measured node placement, edge routes,
and labels to the renderer.

The measured adapter supports nested subgraphs, labeled edges, parallel
connections, cycles, and self-loops. It accepts rectangles, rounded
rectangles, diamonds, circles, stadiums, cylinders, hexagons, and tables.
The measured input limits are 10,000 nodes and 50,000 edges. Individual stages
also bound their work and output geometry.

Use `ferrigura::Renderer::render_with_engine` for Mermaid input or
`ferrigura_tala::layout` for an already measured graph.
[Layout engine guide](../../docs/layout-engines.md)

The Go reference and stage replay instructions are in the
[development harness](../../tools/tala-pilot/README.md). The source pin,
attribution, and file map are in [NOTICE.md](./NOTICE.md).
The TALA port uses [MPL-2.0](./LICENSE). Its Go-compatible random source uses
[BSD-3-Clause](./LICENSE-GO). The authored CSS alpha parser includes code under
the [MIT license](./LICENSE-CSSCOLORPARSER).
