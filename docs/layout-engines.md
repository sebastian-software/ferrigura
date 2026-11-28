# Choose a layout engine

A layout engine places a flowchart’s nodes and routes its connections. Ferrigura’s standard builds use ELK Layered for flowcharts, class diagrams, state diagrams and entity relationship diagrams. The other types keep their own layouts.

Start with ELK for directed workflows, graphs outside the experimental subset, and diagrams that need Mermaid’s geometry in `compat` mode. The [ELK and TALA comparison](https://ferrigura.dev/comparisons/elk-and-tala/) shows the same text with both geometries. In the nested services example TALA takes fewer turns and uses less width, while ELK makes a shallower drawing. ELK uses shorter routes in the directional example. TALA fits the cyclic network into a narrow reading column and uses fewer turns. On the denser service mesh, TALA cuts route length and bends, and ELK has fewer crossings.

## TALA

The CLI and npm distribution include TALA. Rust library consumers enable the
`experimental-tala` Cargo feature. The Rust port accepts a subset of
rectangular flowcharts:

- Up to twelve disconnected rectangles, or an isolated rectangle with one labeled or up to thirty-two unlabeled self-loops.
- Short straight paths and bounded parallel edges. For example, a pair of horizontal edges can carry captions with the same measured height.
- Simple nested containers, and an unlabeled, one-way connection across a single container boundary.
- Connected rectangular compounds with nested groups, labeled edges, and cycles, as exercised by Library Architecture and Service Mesh.

The ordinary layout path also handles rectangular cycles and disconnected components with labeled routes and self-loops.

The [TALA crate README](../crates/ferrigura-tala/README.md) lists the exact shape, size, direction, and topology limits. The comparison shows eight examples rendered by the Rust engine and verified against the pinned Go implementation.

Engine selection belongs to the render call and takes precedence over the Mermaid layout setting in the document. Ferrigura’s default look is available with TALA. Mermaid compatibility mode and unsupported graph shapes or connections return an error when TALA is selected. Ferrigura leaves the engine choice to the caller when a render fails.

## Rust

Add the library with the Cargo feature enabled.

```sh
cargo add ferrigura --features experimental-tala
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
[ELK source notice](../crates/ferrigura-elk/NOTICE.md) · [TALA source notice and upstream pin](../crates/ferrigura-tala/NOTICE.md)
