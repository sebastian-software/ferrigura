# Getting started

Ferrigura renders Mermaid diagram text to standalone SVG in Rust. Start with the
command-line tool to render a file, or embed the library in your application.
The rendering process needs no browser.

## Render a file

Install the published command-line tool:

```sh
cargo install --locked ferrigura-cli
```

Save a diagram as `review.mmd`:

```mermaid
flowchart TD
  draft[Draft] --> review{Review}
  review -->|Approved| publish[Publish]
  review -->|Changes| draft
```

The CLI and Node.js fetch the default fonts on first use and verify their
SHA-256 before caching them. To run offline, set `FERRIGURA_OFFLINE=1` and use
a populated cache, set `FERRIGURA_FONT_DIR` to the directory of verified defaults,
or [register your own fonts](../../docs/fonts.md).

Render it to SVG:

```sh
ferrigura --id review --scheme light -o review.svg review.mmd
```

The SVG contains its labels as text and embeds subsets of the fonts it uses.
Open the file in an SVG viewer, include it in a page, or keep it as a build
artifact. For inline SVG on a page that supplies the same fonts, you can omit
the font data with `--no-embed-fonts`, Rust's `RenderOptions::no_embed_fonts`,
or Node's `noEmbedFonts`. The [CLI reference](../../crates/ferrigura-cli/README.md) covers stdin,
batch output, configuration and exit codes.

## Use the Rust library

Rust reads fonts locally. The example uses the defaults cached by the CLI
command above. Run both as the same user, or set `FERRIGURA_FONT_CACHE` to the
same cache directory for both. You can also [register local font files](../../crates/ferrigura/README.md#supplying-local-fonts)
without installing the CLI.

```sh
cargo add ferrigura
```

```rust
use ferrigura::Value;

let svg = ferrigura::render(
    "flowchart LR\n  A[Draft] --> B[Published]\n",
    &Value::empty_object(),
)?;
```

For many diagrams, reuse a `Renderer` with one resolved configuration. Give
inline diagrams unique IDs when combining them on one page. The
[Rust reference](../../crates/ferrigura/README.md) includes complete examples,
configuration, themes and render options.

## Node.js integration

Install the native Node.js package with Node.js 22.13.0 or newer:

```sh
npm install @ferrigura/core
```

```js
import { Renderer } from '@ferrigura/core';

const diagrams = new Renderer();
const svg = diagrams.render('flowchart LR\n  A[Draft] --> B[Published]\n', {
  id: 'review',
  colorScheme: 'light',
});
```

Keep optional dependencies enabled so npm can install the native binary for your
platform. The first call waits for any download. To avoid blocking a server
on first use, populate the font cache during deployment. The [package reference](../../node/ferrigura/README.md) covers supported
platforms, configuration and render options. Use the
[addon instructions](../../crates/ferrigura-node/README.md) for binding development.

The optional Ferromark adapter renders Mermaid fences in custom builds. It is
not included in Ferromark’s standard npm addon. See the
[Ferromark integration guide](https://github.com/sebastian-software/ferromark/blob/6ee1647d8ffcb1b7469ae26120daa1d829af5675/docs/ferrigura.md)
for that build path.

## Know the supported scope

Ferrigura ports Mermaid 12.4.1. Its
[diagram reference](../../docs/diagrams/README.md) documents coverage and limits
for each of the ten supported types. Geometry comparisons cover the `compat`
rendering on the listed fixtures. The default rendering uses Ferrigura's styling. Its placement
rules vary by diagram type. SVG links can be clickable, but the renderer does not run
callbacks. Flowchart images need explicit dimensions. Math typesetting and
classic themes are unsupported. Register fallback fonts for missing glyphs.

Read [how output differs from Mermaid](../../crates/ferrigura/README.md#how-the-output-differs-from-mermaid)
before replacing an existing renderer. For reproducible gantt output, supply
`RenderOptions::now` when the diagram depends on the current date.
