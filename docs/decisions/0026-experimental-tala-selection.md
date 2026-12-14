# 0026 Select a flowchart layout

**Scope.** The engine selection used by Ferrigura and the distribution
boundary of the TALA port.

## Decision

Request the engine on the render call in Rust with
`Renderer::render_with_engine`, in Node.js with `layoutEngine`, and in the
CLI with `--layout-engine`. Without this request, the diagram keeps the
engine it normally uses. The request takes precedence over the Mermaid
document's layout setting. An explicit `elk` is available for the diagram
types that use ELK. An explicit `tala` lays out flowcharts in either look.
An unavailable engine or unsupported input returns a render error.

With TALA enabled, automatic selection compares small, strongly connected
flowcharts of four to eight rectangles linked by plain `-->` arrows. Groups, self-loops, labeled edges and
more than two extra links beyond the node count rule out the extra search.
TALA must shorten total route length compared with ELK. The main cycle
must connect neighboring grid cells with straight routes. ELK handles ties, unsuccessful trials,
explicit document layouts and `compat` by itself. Selecting TALA explicitly
with `compat` keeps Mermaid styling but uses TALA geometry.

In the default look, Ferrigura checks whether four, six or eight steps form
a cycle in declaration order. It allows one additional return from the second
half to the first step. ELK weights forward connections and centers their
ports. Ferrigura passes two rows or columns of fixed positions to the TALA
router, starting in the declared direction. The additional return may have
two bends. Automatic selection keeps ELK if routing fails.

For other cycles, the compact trial uses 1.75 solver units per SVG unit. This reduces the
solver's 60-unit clearance to about 34 SVG units before placement. Only a
complete grid with unchanged box dimensions can use the trial. The native
reference entry points retain D2's units. The final grid alignment uses the
same spacing in both looks.

The Rust library exposes a `tala` Cargo feature. It links the separately
licensed `ferrigura-tala` crate. The CLI includes TALA in its default features,
and the official npm package includes a TALA-enabled addon. The
`experimental-tala` Cargo feature is an alias for `tala`.

## Consequences

- The Rust option uses a separate method. Existing `RenderOptions` struct
  literals and entry points remain valid.
- The CLI reports the TALA notices and source revision with `--licenses`.
  npm distributes the TALA notices alongside the facade and each native
  platform package, with the original notices for the addon's dependencies.
  Decision 0004 describes the release workflow.
- The Go reference runs in the development harness. Runtime dispatch,
  layout and SVG rendering all run in Rust.

[Release process](./0004-one-version-one-release.md) ·
[License decision](./0013-licenses-of-ported-code.md) ·
[Compatibility mode](./0019-mermaid-geometry-with-compat.md) ·
[Pilot](./0025-tala-pilot.md) ·
[TALA notice](../../crates/ferrigura-tala/NOTICE.md)
