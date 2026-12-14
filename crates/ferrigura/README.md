# ferrigura

ferrigura renders Mermaid diagram text to SVG in Rust, without a browser. It is a port of Mermaid 12.4.1, checked against Mermaid run in Chromium. By default it draws every type in its own look: hairline outlines, color by a node's role, rounded corners and soft shadows, one calm palette for a series, and roomier measures. `RenderOptions { compat: true, ..Default::default() }` draws Mermaid's geometry and look instead, the rendering the checks against Mermaid run on; font and readability fixes apply in both.

The repository is [sebastian-software/ferrigura](https://github.com/sebastian-software/ferrigura).

This crate is the supported Rust facade, including diagram plugin selection. The [1.x compatibility promise](https://github.com/sebastian-software/ferrigura/blob/main/docs/decisions/0022-stable-public-api.md) defines its scope.

## Installation

Add the library with Cargo:

```sh
cargo add ferrigura serde_json
```

`ferrigura::Value` is the type of the configuration. `serde_json` is needed only for the examples that build a configuration from JSON. The minimum Rust version is 1.95.

## Quick start

The Rust library reads fonts locally. To use the defaults, render once with the CLI.
The CLI downloads the pinned font package on a cache miss, verifies it and saves it
for the same user. Run these commands before the Rust examples if the cache is empty.

```sh
cargo install --locked ferrigura-cli
printf 'pie\n  "Dogs" : 386\n' | ferrigura > pets.svg
```

Set `FERRIGURA_FONT_CACHE` to share a specific cache directory across processes.
For offline builds, you can point `FERRIGURA_FONT_DIR` at the eleven verified default
TTF files or pass the directory to `ferrigura::default_fonts::load_directory`.
You can also [register local fonts](#supplying-local-fonts) without installing the CLI.
A host that manages its own downloads can call `ferrigura::default_fonts::ensure_with`
before rendering. Its callback supplies the pinned JSON bytes on a cache miss.

```rust
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use ferrigura::Value;

let text = "pie title Pets\n  \"Dogs\" : 386\n  \"Cats\" : 85\n";
let svg = ferrigura::render(text, &Value::empty_object())?;
assert!(svg.starts_with("<svg "));
# Ok(())
# }
```

`render` takes the diagram text and the configuration, and returns the SVG document as a `String`. An empty object as the configuration gives the defaults.

## Reusing a renderer

`render` keeps a small cache of renderers, keyed by the configuration, so a configuration that is rendered again is resolved once. To render many diagrams with one configuration, make a `Renderer`, which resolves the configuration when it is made:

```rust
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use ferrigura::Renderer;
use ferrigura::Value;

let renderer = Renderer::new(&Value::empty_object());
let pie = renderer.render("pie\n  \"Dogs\" : 386\n  \"Cats\" : 85\n")?;
let flowchart = renderer.render("flowchart LR\n  A[Start] --> B[End]\n")?;
assert!(pie.starts_with("<svg "));
assert!(flowchart.starts_with("<svg "));
# Ok(())
# }
```

A `Renderer` is `Send` and `Sync`, so one renderer can serve renders on several threads at once. For the same configuration, its output is the output of `render`, byte for byte.

## Supplying local fonts

The host can register owned TTF or OTF bytes or read explicit local files. No system-font lookup
or download occurs. The first registered family becomes the primary when the configuration has
no family; configured family names are registration aliases, including CSS family lists.

```rust,no_run
# fn main() -> Result<(), ferrigura::Error> {
use ferrigura::{Renderer, Value};
let renderer = Renderer::builder(&Value::empty_object())
    .with_all()
    .font_file("My Text", "fonts/Text-Regular.ttf")?
    .font_file("My Symbols", "fonts/Symbols.ttf")?
    .font_fallbacks(["My Symbols"])
    .build();
let svg = renderer.render("flowchart LR\n A[Hello →]")?;
# Ok(())
# }
```

`font` and `font_file` register weight 400, upright. `font_face` and `font_file_face` additionally
accept `FontWeight` and `FontStyle`; weights from 1 through 1000 use `FontWeight::Number`.
Registration errors are returned immediately. Registered designs and their fallback chain belong
to this renderer; a missing configured primary name fails with registration guidance. Empty font
options select the verified defaults.

Implicit per-type families inherit the primary; explicit per-type settings and label
`font-family` declarations resolve registered aliases. Code roles require an explicit `monospace`
alias. [Font inputs and renderer roles](https://github.com/sebastian-software/ferrigura/blob/main/docs/fonts.md)
describes fallback, variation defaults, supported roles and viewer coverage limits.

## Choosing the diagram types

Every diagram type is a plugin of the renderer. `Renderer::new` registers all ten; a builder registers only the types a program draws, and the parsers, renderers and layout engines of the other types are then not linked into it, since nothing refers to them.

```rust
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use ferrigura::{Renderer, Value, diagrams};

let renderer = Renderer::builder(&Value::empty_object())
    .with(diagrams::sequence())
    .with(diagrams::pie())
    .build();
let svg = renderer.render("sequenceDiagram\n  Alice->>Bob: Hello\n")?;
assert!(svg.starts_with("<svg "));
// A type that is not registered is refused, not drawn by a hidden default.
assert!(renderer.render("flowchart LR\n  A --> B\n").is_err());
# Ok(())
# }
```

The constructors of `ferrigura::diagrams` are named after the types (`flowchart`, `sequence`, `class`, `state`, `er`, `gantt`, …), and `diagrams::all()` is the list `Renderer::new` uses. A text whose type has no plugin gives `Error::Unsupported`, which names the type.

## Options

`render_with` and `Renderer::render_with` take a `RenderOptions` as well. It holds what is not Mermaid configuration:

| Field            | Type                  | Meaning                                                                                                                                                                                                                                                           |
| ---------------- | --------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id`             | `Option<String>`      | The id of the SVG element, which scopes its styles. It must start with an ASCII letter and contain only ASCII letters, digits, `-` and `_`. By default it is derived from the text, configuration, and render options, including the requested layout engine.     |
| `color_scheme`   | `Option<ColorScheme>` | `Light`, `Dark` or `Auto`. `Auto` writes each color that differs as `light-dark(light, dark)`: inline in a page the diagram follows the page's `color-scheme`, and as a standalone file it follows the viewer's. `None` keeps the colors of the configured theme. |
| `now`            | `Option<i64>`         | The current time in milliseconds since the epoch, for the dates that depend on it: the today marker of a gantt chart and the dates without a day. `None` reads the system clock.                                                                                  |
| `compat`         | `bool`                | `false` (default) draws ferrigura's own look and measures for every type. `true` draws Mermaid's geometry and look for every type.                                                                                                                                |
| `no_embed_fonts` | `bool`                | `false` (default) embeds fonts for standalone SVG. Set `true` for inline SVG when the page loads the same faces under their registered names. Measurement still requires the font files.                                                                          |
| `font_sources`   | `Vec<FontSource>`     | Optional HTTPS sources for used faces when `no_embed_fonts` is true. Each entry matches a family, weight and style. Only the viewer requests these files.                                                                                                         |
| `animation`      | `Option<Animation>`   | Optional draw animation for flowchart, Gantt, mind map, pie, and XY chart. `None` (default) preserves static output; `Some(Animation::default())` draws one line at a time. Unsupported diagram types return an option error.                                     |

```rust
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use ferrigura::{ColorScheme, RenderOptions, Renderer};
use ferrigura::Value;

let renderer = Renderer::new(&Value::empty_object());
let svg = renderer.render_with(
    "pie title Pets\n  \"Dogs\" : 386\n  \"Cats\" : 85\n",
    &RenderOptions {
        id: Some("pets".to_owned()),
        color_scheme: Some(ColorScheme::Auto),
        ..RenderOptions::default()
    },
)?;
assert!(svg.contains("id=\"pets\""));
# Ok(())
# }
```

### Drawing a flowchart over time

```rust
# fn main() -> Result<(), ferrigura::Error> {
use ferrigura::{Animation, RenderOptions, Renderer, Value};

let renderer = Renderer::new(&Value::empty_object());
let svg = renderer.render_with(
    "flowchart LR\n A[Start] --> B[Done]\n",
    &RenderOptions {
        animation: Some(Animation::new(1.5)?),
        ..RenderOptions::default()
    },
)?;
assert!(svg.contains("data-draw-style"));
# Ok(())
# }
```

`Animation::default()` has speed `1` and `AnimationOrder::Source`, drawing one
line at a time. Speed multiplies an average of 700 SVG user units per second along each routed
path. Longer diagrams take proportionally longer, rather than drawing faster.
The speed must be finite and greater than zero. Set `animation.order` to
`AnimationOrder::Flow` for parallel branches and first-arrival node reveals.
Each connection, bar, or sector eases in and out independently within its duration.

The output embeds CSS and masks without JavaScript. Nodes fade in over 80 ms;
subgraph frames and the title stay visible. The complete drawing is shown when
the viewer requests reduced motion. Flowchart, Gantt, mind map, pie (including
donut), and XY chart support this option. For charts, `Flow` starts
independent elements together. See [draw animation](https://github.com/sebastian-software/ferrigura/blob/main/docs/animation.md)
for the behavior of each type.

## Errors

The functions return `ferrigura::Error`, which implements `std::error::Error`. Errors cover diagram detection and parsing, invalid configuration such as a host limit, invalid render options such as a malformed `id`, and font registration, resolution, reading, or measurement. In supplied-font mode, an unresolved family list returns an error naming the family and explaining registration. If no fonts are registered and the verified defaults are unavailable, rendering returns a font error.

## Configuration

The configuration is Mermaid's `initialize` object, as a `Value`. A diagram can add to it with front matter or with directives, as in Mermaid:

```text
---
config:
  themeVariables:
    pie1: "#00ff00"
---
pie
  "Dogs" : 386
```

```text
%%{init: {"themeVariables": {"pie1": "#00ff00"}}}%%
pie
  "Dogs" : 386
```

Building the configuration in Rust:

```rust
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use ferrigura::Value;

let config = Value::from(serde_json::json!({
    "themeVariables": { "pie1": "#00ff00" }
}));
let svg = ferrigura::render("pie\n  \"Dogs\" : 386\n", &config)?;
assert!(svg.contains("#00ff00"));
# Ok(())
# }
```

Two themes ship: `redux-color` (light) and `redux-dark-color` (dark), which are Mermaid's current defaults. The `theme` setting takes either name. The Mermaid aliases `dark`, `neo-dark` and `redux-dark` also select the dark theme. Other recognized names select the light theme. An unrecognized name such as `mydark` leaves the inherited theme in place. `themeVariables` override the color values of the theme.

Use literal `true` and `false` for boolean options. A value such as `yes`, `"true"`, or `1` falls back to the option's default when the renderer reads it. Call `Renderer::config_warnings(text)` to check the merged configuration for a diagram. Each warning gives the option path, expected type, value found, and how the renderer handled it.

## Diagram types

ferrigura draws ten Mermaid diagram types. The [diagram reference](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/README.md) documents the settings, test coverage and known gaps for each type.

| Group  | Diagram        | Header                            |
| ------ | -------------- | --------------------------------- |
| Graphs | Flowchart      | `flowchart`, `graph`              |
|        | State          | `stateDiagram`, `stateDiagram-v2` |
|        | Class          | `classDiagram`, `classDiagram-v2` |
|        | ER             | `erDiagram`                       |
| Single | Mindmap        | `mindmap`                         |
|        | Sequence       | `sequenceDiagram`                 |
|        | Gantt          | `gantt`                           |
| Charts | XY chart       | `xychart`, `xychart-beta`         |
|        | Pie            | `pie`                             |
|        | Quadrant chart | `quadrantChart`                   |

A text of any other Mermaid diagram type is refused with `Error::Unsupported`, whose message names the type and lists the ten. `DiagramType::ALL` is the list.

```rust
let error = ferrigura::render("sankey-beta\n  a,b,8\n", &ferrigura::Value::empty_object()).unwrap_err();
assert!(matches!(error, ferrigura::Error::Unsupported(_)));
assert!(error.to_string().starts_with("ferrigura does not draw sankey diagrams; it draws flowchart"));
```

## How the output differs from Mermaid

- Labels are SVG `text` and `tspan` elements, not HTML in `foreignObject`. Markdown in labels (bold, italic, code and line breaks) is written as styled text runs. `htmlLabels` is accepted, and labels are drawn as SVG text either way.
- Text is measured with the host-registered designs and explicit fallback chain. The default families are Lexica Ultralegible (regular, italic, bold and bold italic) and Atkinson Hyperlegible Mono for code. By default, the SVG embeds the selected faces in `@font-face` data URIs: the embedder subsets TrueType, CFF, and CFF2 outlines.
- Supplied-font renders use registered fallback faces. The default font package supplies three fallbacks for symbols and emoji, covering the arrows (U+2190 to U+21FF), the text-default symbols of U+2600 to U+27BF that the symbol face covers, and the emoji with emoji presentation.
- Colors are CSS custom properties, declared on the diagram's own id. Each element also carries its concrete color as a presentation attribute, for viewers that do not read custom properties.
- Each diagram's styles are scoped to its id, so several SVG diagrams can share one page. Give each repeated instance of the same text, configuration, and options its own explicit id when inlining them together.
- The renderer does not execute JavaScript or implement click callbacks. With `securityLevel: loose`, link and image URLs can pass through without sanitization. The `sandbox` setting can change link targets but does not isolate the SVG in a browser.
- The output is SVG only.
- `Renderer::render_with_warnings` returns uncovered-character diagnostics with the SVG. Embedded SVG draws the primary face's missing glyph and preserves the original label in accessibility metadata. Name-only SVG leaves fallback to the viewer.

Flowcharts, class, state and ER diagrams use ELK Layered by default. With the `tala` feature, small feedback loops can automatically use a shorter TALA grid. An explicit TALA request works in either look. Mindmaps use ferrigura's tree layout by default and cose-bilkent in `compat`. Both modes respect an explicit `layout: tidy-tree` or `layout: elk`.

The geometry of the `compat` output (node and label boxes, edge paths and the viewBox) is compared with Mermaid 12.4.1 run in Chromium, on macOS. It agrees within 0.05 px on every fixture that the comparison covers. The [coverage table](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/README.md) lists the inputs compared and the exclusions by type. The comparison leaves out a fixture only for a stated reason, such as `look: handDrawn`, a layout algorithm other than ELK Layered, or a character that no registered fixture face covers.

Repeatable SVG output on a given build and target depends on the same text, configuration, render options and fonts. Set `RenderOptions::now` for a gantt chart that depends on the clock. The [reproducibility checks](https://github.com/sebastian-software/ferrigura/blob/main/docs/decisions/0018-deterministic-output.md) pin whole-corpus bytes on Linux arm64 and compare a sample of SVGs across native targets.

Registered primary and fallback faces can extend glyph coverage beyond the compatible defaults. An uncovered character is measured with the primary face’s missing glyph, while an SVG viewer may substitute a system font with different metrics. Matching layout requires coverage; coverage alone does not establish complete shaping or bidirectional layout for every writing system. See [font inputs](https://github.com/sebastian-software/ferrigura/blob/main/docs/fonts.md) for the contract.

## Not supported yet

- `look: handDrawn`. Shapes take the `classic` geometry as plain SVG elements, without the hand-drawn strokes.
- Math in labels (`$$...$$`, KaTeX). It is not typeset.
- Mermaid's classic themes (`default`, `dark`, `forest` and `neutral`). A theme name that is not one of the two shipped themes gives one of them, as described above.
- Automatic image sizing and icon packs. A flowchart image can reference a URL when you supply `assetWidth` and `assetHeight`. The renderer does not fetch it. Icons use a fallback shape.
- ELK layout algorithms other than `elk.layered`. A diagram that names another one is laid out with `elk.layered`.

## Alternatives

Other projects render Mermaid's syntax too. Which one fits depends on where the diagrams are drawn and how close to Mermaid they must look; [the comparison](https://github.com/sebastian-software/ferrigura/blob/main/docs/comparisons/README.md) sets them side by side, with measured sizes and render times.

| Project                                                                | A fit when                                                                                                                                                 |
| ---------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Mermaid](https://mermaid.js.org/)                                     | Diagrams are drawn in a browser, with click callbacks, tooltips and the newest diagram types first. On a server it needs a headless browser (mermaid-cli). |
| [Pele](https://pele.run/)                                              | Speed matters most, in any JavaScript runtime, and a layout and style of its own are fine.                                                                 |
| [merman](https://github.com/Latias94/merman)                           | Mermaid's drawing is wanted in Rust with output beyond SVG (PNG, PDF, ASCII) or bindings such as WebAssembly and Python, measured without bundled fonts.   |
| [mermaid-rs-renderer](https://github.com/1jehuang/mermaid-rs-renderer) | A small, fast Rust renderer with a layout of its own is enough, for 23 of the diagram types.                                                               |
| ferrigura                                                              | Standalone SVG with embedded fonts is wanted for one of the ten supported Mermaid types, in Rust, on the command line or in Node.js.                       |

## Licenses

Ferrigura’s core is MIT-licensed, as Mermaid is. Ferrigura ports Mermaid 12.4.1 and retains its license in the repository’s `LICENSE` file. The ELK Layered port is licensed under EPL-2.0, and the TALA port is licensed under MPL-2.0. See the [layout engine guide](https://github.com/sebastian-software/ferrigura/blob/main/docs/layout-engines.md) for the covered source and selection examples. The `NOTICE.md` files in `ferrigura-cose`, `ferrigura-jsmath`, `ferrigura-path` and `ferrigura-render` credit other ported code.

Lexica Ultralegible, Atkinson Hyperlegible Mono, Noto Sans Math (the arrows) and Noto Sans Symbols 2 use the SIL Open Font License 1.1. The emoji font is a cut of Twemoji Mozilla 0.7.0, whose code is under Apache-2.0. Its art is under the Creative Commons Attribution 4.0 license. The emoji art comes from Twemoji (<https://twitter.github.io/twemoji>), used and redistributed under that license. The font holds only the 1,185 emoji with emoji presentation that the source covers, and its hinting is dropped. The separate default font package includes the licenses and attribution.

## Embedding untrusted diagrams

Keep the host's default `securityLevel: strict` and keep `securityLevel` in the protected `secure` keys.
Never use `loose` for untrusted input. Even under `strict`, SVG can contain clickable links that open
a new tab, remote images, and CSS references such as `url(...)`. A browser displaying the result can
request resources that the renderer never fetched.

For a static preview, use an [`<img>` element](https://developer.mozilla.org/en-US/docs/Web/SVG/Guides/SVG_as_an_image).
Links inside the image are inactive and external resources may be unavailable. Those restrictions
do not apply when someone opens the SVG as a document. Serve untrusted SVG files from an isolated
origin. If you inline the SVG, sanitize it for the embedding page, including link
destinations, image sources, and CSS. Restrict resource origins with a Content Security Policy,
including [`img-src`](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/img-src)
for images.

Rendering is synchronous. Run untrusted renders in a separate process with a memory limit and
a deadline so the host can terminate an expensive render. The input limits below do not bound
rendering time or memory.

## Input limits

The host configuration supports `maxTextSize` (default 50,000) and `maxEdges` (default 500). Both must be non-negative integers no greater than JavaScript’s maximum safe integer and representable on the host; invalid values return a configuration error. The facade counts the entire input in UTF-16 code units before detection or parsing, including comments, directives, front matter, and line endings. Inputs above `maxTextSize` return an error. The flowchart parser rejects edges above `maxEdges` before layout. Diagram configuration cannot change either host limit, even when the host customizes `secure`. These limits apply to the Rust, CLI, and Node rendering interfaces, not direct syntax-crate calls.
