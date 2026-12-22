# 0026 Select a flowchart layout

**Scope.** The engine selection used by Ferrigura and the distribution
boundary of the TALA port.

ELK Layered and TALA are the two flowchart layout engines. Both are supported
engines with the same standing: their selection is part of the public
interface described in [0022](./0022-stable-public-api.md).

## Decision

Request the engine on the render call in Rust with
`Renderer::render_with_engine`, in Node.js with `layoutEngine`, and in the
CLI with `--layout-engine`. Without this request, the diagram keeps the
engine it normally uses. The request takes precedence over the Mermaid
document's layout setting. An explicit `elk` is available for the diagram
types that use ELK. An explicit `tala` lays out flowcharts in either look.
An unavailable engine or unsupported input returns a render error.

Without a request, a flowchart's Mermaid `layout` setting, from the document
or the site configuration, selects the engine: `tala` selects TALA, and
every other name selects ELK. The setting is a preference, as in Mermaid's
own TALA package: when TALA reports an unsupported graph or exhausted layout
work, the flowchart is drawn with ELK as if no layout were named, without the
automatic comparison and without a warning, since the render call has no
channel for one. Other TALA failures, such as an invalid measured graph or an
internal invariant, remain render errors. A build
without TALA lays out `layout: tala` with ELK, as it does any layout name it
does not run, so a document written for Mermaid still renders. A
`flowchart-elk` header selects ELK. Other diagram types keep their own
layout for `layout: tala`.

With TALA enabled, automatic selection compares small, strongly connected
flowcharts of four to eight rectangles linked by plain `-->` arrows. Groups, self-loops, labeled edges and
more than two extra links beyond the node count rule out the extra search, and so
does a pinned node, which only TALA places.
TALA must shorten total route length compared with ELK. The main cycle
must connect neighboring grid cells with straight routes. ELK handles ties, unsuccessful trials,
and documents that name a layout.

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
same spacing in both looks. A layout with pinned nodes takes neither the
compact trial, the folds nor the final alignment, so every node stays where
TALA put it.

The Rust library exposes a `tala` Cargo feature. It links the separately
licensed `ferrigura-tala` crate. The CLI includes TALA in its default features,
and the official npm package includes a TALA-enabled addon.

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
[Pilot](./0025-tala-pilot.md) ·
[TALA notice](../../crates/ferrigura-tala/NOTICE.md)
