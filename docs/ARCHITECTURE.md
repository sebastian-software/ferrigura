# Architecture

ferrigura renders Mermaid diagram text to SVG in Rust, without a browser ([0006](./decisions/0006-rust-only-no-browser.md)). It draws a [fixed list of ten diagram types](./decisions/0024-a-fixed-list-of-diagram-types.md) and names other types in its error. This page maps what happens to a diagram and which crate does it. The [decisions](./decisions/README.md) give the rationale, [LEARNINGS.md](./LEARNINGS.md) records what the port uncovered, and the [diagram reference](./diagrams/README.md) covers each type's implementation and known gaps.

## From text to SVG

![Diagram text is preprocessed and detected, then parsed into the canonical model. The model and the typed view of the configuration and theme go into layout and rendering, which writes SVG with embedded font subsets.](./images/architecture.svg)

1. **Preprocess and detect** (`ferrigura-syntax`): line endings are normalized, the YAML front matter and the `%%{init}%%` directives are read, and the detector picks the diagram type from the start of the text. A header of a Mermaid type that ferrigura does not draw is recognized as such, and the facade refuses the text with `Error::Unsupported`. Invalid YAML front matter reports the parser error with a line and column in the original diagram text.
2. **Parse** (`ferrigura-syntax`): a hand-written parser per diagram type fills a DB that follows Mermaid's diagram DB ([0007](./decisions/0007-hand-written-parsers.md)).
3. **Model** (`ferrigura-model`): the DB's state as the canonical model of the type, the form the harness compares with the reference ([0008](./decisions/0008-canonical-model-and-typed-views.md), [canonical-model.md](./canonical-model.md)).
4. **Configuration and theme** (`ferrigura-model`, `ferrigura`): defaults per process, the site configuration and theme per `Renderer`, the diagram's front matter and directives per render, kept for the last few that a `Renderer` saw; the renderer receives a typed, read-only `Context` ([0008](./decisions/0008-canonical-model-and-typed-views.md), [0011](./decisions/0011-themes-as-css-variables.md)).
5. **Lay out and render** (`ferrigura-render`). Sequence diagrams, Gantt charts, XY charts, pie charts and quadrant charts have their own renderers. The unified renderer builds layout data from the diagram model. Flowcharts, state, class and ER diagrams use [ELK Layered](./decisions/0012-layout-engines-ported-exactly.md) by default. TALA-enabled builds [compare layouts](./layout-engines.md) for small cycles. Callers can also select TALA explicitly in either look. Mindmaps use the unified shapes with ferrigura's tree layout by default and cose-bilkent in `compat` unless the document selects tidy tree or ELK.
6. **Text** (`ferrigura-text`): every label is measured and wrapped with registered fonts or the verified defaults. By default, the SVG embeds subsets of TrueType, CFF, and CFF2 faces. For inline SVG, the host can supply the same fonts on the page and request family names only ([0009](./decisions/0009-svg-text-labels.md), [0010](./decisions/0010-text-measurement-and-fonts.md)).

Font data lives outside the binaries. The Rust library reads verified files from `FERRIGURA_FONT_DIR` if set. Otherwise it reads the default package from a shared cache. The CLI and the Node.js facade can populate the cache on first use unless `FERRIGURA_OFFLINE=1`. The Node.js facade handles the download in a worker while the synchronous caller waits. The native addon reads local data only. Explicit font registration bypasses the defaults.
The addon catches unwinding Rust panics at the Node.js boundary and throws JavaScript errors.

The facade, `ferrigura`, ties it together: `Renderer::new(config)` resolves the configuration once, `renderer.render(text)` returns the SVG, and `ferrigura::render(text, config)` is the shorthand. Each diagram type is a plugin of the renderer: `Renderer::new` registers all of them, and `Renderer::builder(config).with(diagrams::sequence())` registers only the types a program draws, so that it links only those; the Node addon picks them with one cargo feature per type, all by default ([0020](./decisions/0020-diagram-types-as-plugins.md)).

Render options are separate from Mermaid configuration. By default, every diagram type is drawn in ferrigura's own look and with its own measures ([0023](./decisions/0023-the-default-rendering.md)): its colors are laid under the user's theme variables, the style sheet and shapes add hairline outlines, roles, rounded corners and soft shadows, and for the graphs nodes, spacings and group paddings are sized anew before the unchanged layout engine runs, with steps of its own around the engine; sequence diagrams and mindmaps have a layout of their own, and the charts take the look on their layout. `compat: true` alone draws Mermaid's geometry and look for every type ([0019](./decisions/0019-mermaid-geometry-with-compat.md)); it is the rendering the checks against the reference run on. In code, the default is the tone a render carries (`design: Option<Tone>` in `ferrigura-render`'s sections, with the look in `design.rs`), and `None` is `compat`. Render options are passed to each plugin per render and do not change the cached configuration.

Flowchart, Gantt, mind map, pie, and XY chart accept optional
[draw animation](./animation.md) ([0021](./decisions/0021-optional-svg-draw-animation.md)).
Their paint steps pass final paths, bars, or arcs to `ferrigura-render::animation`,
which computes timing and emits embedded CSS and reveal masks. The default draws
one line at a time, with length-based timing and independent easing for each
section. The viewer plays the effect; Rust still
computes one complete layout without a browser. An absent option keeps the SVG
unchanged.

## Crates

A Cargo workspace under `crates/`. Diagram types are modules inside the crates, not crates of their own. A program chooses the types it links through the facade's plugins ([0020](./decisions/0020-diagram-types-as-plugins.md)).

The implementation crates expose experimental APIs. The documented `ferrigura` facade and its plugins carry the [1.x compatibility promise](./decisions/0022-stable-public-api.md).

| Crate              | Does                                                                                                                        | License                                                 |
| ------------------ | --------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------- |
| `ferrigura`        | The facade: `Renderer`, `render`, `RenderOptions`; the repository's root package                                            | MIT                                                     |
| `ferrigura-cli`    | The command-line tool `ferrigura`                                                                                           | MIT                                                     |
| `ferrigura-node`   | The Node.js addon (napi-rs), published through npm, not crates.io ([0016](./decisions/0016-npm-packages-via-napi.md))       | MIT                                                     |
| `ferrigura-syntax` | Preprocessing, detection, the lexers and parsers of the diagram types, YAML, sanitization                                   | MIT                                                     |
| `ferrigura-model`  | The canonical models, the configuration (generated from `schema/config.schema.yaml` by `build.rs`), themes and tokens       | MIT                                                     |
| `ferrigura-render` | The renderers, the unified renderer (shapes, clusters, edges, the ELK glue, the tidy tree), the Markdown reader, SVG output | MIT                                                     |
| `ferrigura-text`   | Font registration, default font verification, measurement, wrapping and subsetting                                          | MIT                                                     |
| `ferrigura-elk`    | ELK Layered, ported from Java                                                                                               | EPL-2.0                                                 |
| `ferrigura-tala`   | Optional flowchart layout and edge routing, ported from D2                                                                  | MPL-2.0 AND BSD-3-Clause AND MIT                        |
| `ferrigura-cose`   | cose-bilkent, the default mindmap layout in `compat`                                                                        | MIT                                                     |
| `ferrigura-jsmath` | JavaScript's `Math` as V8 computes it, bit for bit                                                                          | MIT AND Apache-2.0 WITH LLVM-exception AND BSD-3-Clause |
| `ferrigura-path`   | Chromium's bounding box of an SVG path, bit for bit                                                                         | MIT AND BSD-3-Clause                                    |

Licenses follow the sources of the ported code ([0013](./decisions/0013-licenses-of-ported-code.md)); each crate that ports or bundles anything lists it in its `NOTICE.md`.

## Around the crates

| Path              | Holds                                                                                                                                                                                                                 |
| ----------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `node/`           | The npm packages: the facade `@ferrigura/core` and the platform packages ([0016](./decisions/0016-npm-packages-via-napi.md))                                                                                          |
| `tools/port`      | The harness: the differential runs against the reference, the geometry runs in Chromium, the corpus capture tools, and the lint and format setup of the repository ([0015](./decisions/0015-differential-testing.md)) |
| `tools/reference` | The pin, the patches and `setup.sh`, which build the reference ([0014](./decisions/0014-upstream-reference-at-a-pin.md))                                                                                              |
| `tools/size`      | `measure.mjs`, which measures what each diagram type adds to the Node addon for the [size page](https://ferrigura.dev/architecture/size/)                                                                             |
| `tools/snapshots` | `diff.sh`, which shows which renders a change moved                                                                                                                                                                   |
| `tools/release`   | `publish-crates.sh`, for publishing a release by hand ([0004](./decisions/0004-one-version-one-release.md))                                                                                                           |
| `e2e/diagrams`    | The fixtures: the `.mmd` corpus the harness and the tests render; `e2e/platform/dev-diagrams` holds more inputs                                                                                                       |

## Limits

What ferrigura does not do, on purpose or not yet:

Rendering is synchronous. The host-controlled `maxTextSize` and `maxEdges` limits bound input size and flowchart edges, but do not impose a time or memory deadline. A service accepting untrusted diagrams can run renders in a separate process with its own time and memory limits and terminate that process when needed.

- **Out of scope:** the diagram types of Mermaid other than the ten ferrigura draws, which give an error that names them ([0024](./decisions/0024-a-fixed-list-of-diagram-types.md)); browsers and WebAssembly, raster output, Mermaid's JavaScript API and callbacks ([0006](./decisions/0006-rust-only-no-browser.md)); HTML labels and math in labels ([0009](./decisions/0009-svg-text-labels.md)); `look: handDrawn`; the dagre layout and the ELK algorithms other than Layered ([0012](./decisions/0012-layout-engines-ported-exactly.md)); Mermaid's classic themes ([0011](./decisions/0011-themes-as-css-variables.md)).
- **Font coverage:** hosts can register primary and fallback faces beyond the verified defaults. For uncovered characters, embedded SVG uses the primary missing glyph and carries the original label for accessibility. In name-only mode, viewers may substitute another font. Character coverage alone does not establish complete shaping or bidirectional layout for every writing system. See [font inputs](./fonts.md).
- **Not yet:** automatic image sizing and icon packs. Flowchart image shapes can reference an image when the diagram supplies `assetWidth` and `assetHeight`. The [diagram pages](./diagrams/README.md) list what each type still lacks.
