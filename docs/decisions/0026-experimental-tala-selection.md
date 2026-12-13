# 0026 Select TALA explicitly

**Scope.** The engine selection used by Ferrigura and the distribution
boundary of the TALA port.

## Decision

Request the engine on the render call in Rust with
`Renderer::render_with_engine`, in Node.js with `layoutEngine`, and in the
CLI with `--layout-engine`. Without this request, the diagram keeps the
engine it normally uses. The request takes precedence over the Mermaid
document's layout setting. An explicit `elk` is available for the diagram
types that use ELK. An explicit `tala` lays out flowcharts in Ferrigura's
default look.

`compat` keeps the Mermaid-reference geometry. A TALA request with `compat`,
an unavailable engine, or an unsupported input returns a render error.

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
