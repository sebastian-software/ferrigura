# ferrigura-node

`ferrigura-node` is the Node.js addon of [ferrigura](https://github.com/sebastian-software/ferrigura). It is a native addon built with napi-rs, so it renders Mermaid diagram text to SVG in the Node.js process, without a browser. It is for Node.js only: there is no WebAssembly build.

Install the npm facade with `npm install @ferrigura/core`; npm selects the native
package for your platform. See [the npm package reference](https://github.com/sebastian-software/ferrigura/blob/main/node/ferrigura/README.md)
for supported platforms and the JavaScript API. The raw addon workflow below is
for binding development.

## Building and loading

From a checkout of the repository:

```sh
cargo build -p ferrigura-node
```

The build writes the library to `target/debug/`, as `libferrigura_node.dylib` on macOS, `libferrigura_node.so` on Linux and `ferrigura_node.dll` on Windows. Node loads a `.node` file with `process.dlopen`, which the addon's tests do too:

```js
const addon = { exports: {} };
process.dlopen(addon, 'target/debug/libferrigura_node.dylib');
const { render, Renderer } = addon.exports;
```

Run the tests from the repository root with `node --test crates/ferrigura-node/test/render.test.mjs`.

For a custom addon with TALA, run
`cargo build -p ferrigura-node --features tala`. Load it as above and pass
the engine in the render options:

```js
const svg = render('flowchart LR\n A[Input]\n', undefined, { layoutEngine: 'tala' });
```

## Choosing the diagram types

The published addon draws every diagram type. The crate has one cargo feature per type, named as its constructor in `ferrigura::diagrams` (`flowchart`, `sequence`, `class`, `state`, `er`, `gantt`, …), and `all`, the default. A program that ships its own addon builds it with the types it draws; the parsers, renderers and layout engines of the other types are then not linked into it:

```sh
cargo build --profile release-node -p ferrigura-node --no-default-features --features flowchart,sequence
```

Node loads the library with `process.dlopen` as above. A text whose type the build leaves out throws an `Error` that names the type and says it is not registered. Under the release profile on macOS arm64, the addon with `sequence` alone is 6.0 MB (2.9 MB gzipped), with `flowchart`, `sequence`, `class`, `state` and `er` 8.1 MB (3.9 MB), with `all` 11.8 MB (5.7 MB).

## render(text, config?, options?, fonts?)

Returns the SVG document of a diagram as a string.

- `text` is the diagram text.
- `config` is the configuration that `mermaid.initialize` takes, as an object. Without it, the defaults apply. Front matter and `%%{init}%%` directives in `text` apply on top of it, as in Mermaid.
- `options` is an object with these optional fields:
  - `id`: the id of the SVG element, which scopes its styles. It must start with an ASCII letter and contain only ASCII letters, digits, `-` and `_`. By default it is derived from the text and the configuration, so the same input gives the same id.
  - `compat`: `false` (default) draws every diagram type in ferrigura's own look: hairline outlines, color by a node's role, rounded corners and soft shadows, with roomier nodes, spacing and group padding. `true` draws Mermaid's geometry and look. Font and readability fixes apply in both.
  - `now` fixes the clock in UTC milliseconds since the Unix epoch. Use an integer within ±8640000000000000.
  - `animation` enables a one-time draw animation for flowcharts, Gantt charts, mindmaps, pie charts and XY charts. Pass `{}` for the defaults, or set a positive finite `speed` multiplier and an `order` of `'source'` or `'flow'`.
  - `layoutEngine`: `'elk'` selects ELK Layered for diagram types that use it. `'tala'` selects TALA for flowcharts. The published addon includes TALA. For a custom build, enable the `tala` Cargo feature. Unsupported diagrams and `compat: true` return a render error with TALA selected.
  - `colorScheme`: `'light'`, `'dark'` or `'auto'`. `'auto'` writes each color that differs as `light-dark(light, dark)`: inline in a page the diagram follows the page's `color-scheme`, and as a standalone file it follows the viewer's. By default the configured theme decides the colors.

```js
const svg = render(
  'pie\n  "Dogs" : 386\n  "Cats" : 85\n',
  { themeVariables: { pie1: '#00ff00' } },
  {
    id: 'pets',
    colorScheme: 'auto',
  }
);
```

`render` throws an `Error` with the message of the render error. It throws for text that is not a diagram or does not parse, for a configuration value of the wrong type, and for a color scheme or an id that is not valid.

## new Renderer(config?, fonts?)

A `Renderer` resolves the configuration once, when it is made, for many renders:

```js
const renderer = new Renderer({ themeVariables: { pie1: '#00ff00' } });
const first = renderer.render('pie\n  "Dogs" : 386\n', { id: 'pets' });
const second = renderer.render('flowchart LR\n  A --> B\n');
```

`renderer.render(text, options?)` takes the same `text` and `options` as `render` and gives the same SVG that `render` gives with the same configuration, byte for byte. It throws in the same cases.

## Host-supplied font bytes

The raw addon accepts bytes only. Read files in JavaScript or use the npm facade's
`path` input; the addon does not read font files, discover system fonts, or fetch
URLs:

```js
const fonts = { fonts: [{ family: 'Project Sans', data: new Uint8Array(fontBytes) }] };
const renderer = new Renderer({}, fonts);
const svg = renderer.render('flowchart LR\n A[Hello]');
```

Each face has a family name, required `Uint8Array` data (including `Buffer`), an
optional integer weight from 1 through 1000 (default 400), and optional style
`'normal'` (default) or `'italic'`. Font bytes are validated and copied during
construction. The first registered family is used unless configuration names a
family explicitly. `fallbacks` lists additional family names in order. The
primary CSS family list must resolve to a registered face; unknown names in that
list or fallback chain are skipped without file discovery or network loading.
The same object is the fourth argument of `render`; per-render SVG options stay
in the existing third argument. Invalid registration throws immediately. Used
font data stays embedded: TrueType faces are subset to used glyphs, while
CFF/CFF2 currently embed the complete face and can produce larger SVGs. Calls
without fonts preserve bundled defaults.

## What the addon does not take

Gantt charts use the system clock for the today marker and dates without a day unless you pass `now`.

For the rest of what ferrigura does with a diagram, including its differences from Mermaid and what it does not support yet, see the [ferrigura README](https://github.com/sebastian-software/ferrigura/blob/main/crates/ferrigura/README.md).
