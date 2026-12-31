# ferrigura-cli

`ferrigura-cli` is the command-line tool of [ferrigura](https://github.com/sebastian-software/ferrigura). It renders Mermaid diagram files to SVG, without a browser. The binary is called `ferrigura`.

## Installation

```sh
cargo install ferrigura-cli
```

This installs the `ferrigura` binary with TALA available via `--layout-engine tala`.
Use `ferrigura --licenses` for the layout engine notices and the corresponding
release source. Install with `--no-default-features` to omit TALA.

To install it from a checkout of the repository:

```sh
cargo install --path crates/ferrigura-cli
```

## Usage

```text
Renders Mermaid diagrams to SVG.

Usage: ferrigura [OPTIONS] [FILE]...
       ferrigura fonts fetch [OPTIONS] FAMILY...

Arguments:
  [FILE]...  The diagram texts. Standard input is read when no FILE is given, or for `-`. Several
             files are rendered through one renderer, in the order given. Without --output or
             --output-dir, their SVGs follow each other on standard output.

Options:
  -c, --config <FILE>     The configuration as a JSON object, what `initialize` takes
      --no-embed-fonts    Omit font data from the SVG while keeping text measurements
      --font-source <FAMILY:WEIGHT:STYLE=URL>
                          Name an HTTPS face in the SVG with --no-embed-fonts
      --font-lock <FILE>  Register the verified faces from a local font lock
      --font <FAMILY=FILE> Register a local font as weight 400, normal; repeat for more families
      --font-face <FAMILY:WEIGHT:STYLE=FILE>
                          Register a face with weight 1..1000 and style normal or italic
      --font-fallback <FAMILY>
                          Add a registered fallback family, in order; repeat for more families
      --now <MILLISECONDS> Fixed UTC time as integer milliseconds since the Unix epoch
      --id <ID>           The id of the SVG element, which scopes its styles
      --scheme <SCHEME>   The colors: `light`, `dark`, or `auto` to follow the viewer's
                          color scheme. By default the configured theme decides.
      --layout-engine <ENGINE>
                          `elk` or `tala` (requires a TALA-enabled build)
      --animate           Draw a supported diagram once, one line at a time, with embedded CSS
      --animation-speed <N>
                          Positive multiplier of 700 SVG units/s on average; enables animation
      --animation-order <ORDER>
                          `source` (default) or `flow` for parallel branches; enables animation
  -o, --output <FILE>     Write the SVG to FILE instead of standard output (one input only)
      --output-dir <DIR>  Write each SVG to DIR/<name>.svg, named after its input file
                          (file inputs only)
  -h, --help              Print this help
  -V, --version           Print the version
      --licenses           Print the layout engine license texts and source notices
```

Without a `FILE`, the diagram text is read from standard input. `-` also means standard input.

## Font embedding

Without `--font`, `--font-face` or `--font-lock`, the CLI downloads the default
fonts on first use and reuses the cached files. Set `FERRIGURA_FONT_CACHE` to choose
the cache root. Set `FERRIGURA_OFFLINE=1` to prevent automatic downloads.
Offline renders need a populated cache, the default faces in
`FERRIGURA_FONT_DIR`, or explicitly supplied fonts.

The SVG embeds its fonts by default. When the host page provides the same
fonts under the same family names, omit the font data with
`ferrigura --no-embed-fonts diagram.mmd > diagram.svg`. The CLI still needs
the faces to measure text and lay out the diagram. Add
`--font-source "Project Mono:400:normal=https://example.org/mono.woff2"`
to reference a matching web font. Repeat for other designs. Only the SVG viewer
can request those URLs.

## Custom fonts

The host can fetch explicitly selected catalog families before rendering:

```sh
ferrigura fonts fetch "Source Sans 3" "JetBrains Mono" --alias "monospace=JetBrains Mono"
ferrigura --font-lock ferrigura-fonts.lock.json diagram.mmd > diagram.svg
```

See the [font catalog](https://github.com/sebastian-software/ferrigura/blob/main/docs/fonts.md#open-font-catalog)
for families and styles. Fetch once online for each catalog version before using `--offline`.
Existing locks still work with their cached files.

Fetching verifies the pinned catalog and every selected face with SHA-256, stores them in
`.ferrigura-font-cache/sha256/`, and writes a local lock with absolute cache paths.
The first family is the default; other selected families become fallbacks only when
named with repeatable `--fallback` options, in order. Family names match without ASCII
case differences. Add another registered name with `--alias "monospace=Atkinson Hyperlegible Mono"`
when a diagram needs that font role.

Use `--cache DIR` and `--lock FILE` to choose locations, or `--offline` to require
already verified cache entries. `--manifest URL --sha256 HEX --base URL` selects a
different pinned HTTPS catalog and its same-origin asset base; the base ends in `/`.
Run `ferrigura fonts fetch --help` for the options. Rendering reads and verifies the
local lock and face files; it does not fetch fonts or accept URLs from a diagram. The
lock's absolute paths are local to the machine that created it.

To use protected downloads, set `FERRIGURA_DOWNLOAD_TOKEN` in the environment and pass
`--protected` to `fonts fetch`. The token is needed only for cache misses; verified cached
files can be reused without it, including with `--offline`. Protected fetching is available
for the built-in catalog only and does not fall back to public downloads. Custom catalog
and asset-base options cannot be combined with `--protected`. Without that option, the
existing public catalog path remains available.

Register a named local file before rendering; no system fonts or network sources
are discovered:

```sh
ferrigura --font "Project Sans=./fonts/regular.ttf" diagram.mmd > diagram.svg
```

`--font` is repeatable and defaults to weight 400 and normal style. The first
registered family is the default unless `--config` explicitly sets `fontFamily`.
Use `--font-face "Project Sans:600:italic=./fonts/italic.ttf"` for a face with an
integer CSS weight from 1 through 1000 and normal or italic style.
Paths are relative to the process directory and can contain `:` or `=`.

Register fallback faces with `--font` or `--font-face`, then give their names in
order with repeatable `--font-fallback "Symbols"`. When custom fonts are used,
the primary CSS family list must resolve to a registered face. Unknown names
in that list or the explicit fallback chain are skipped; they never trigger
discovery. A registered fallback can supply an entire label. Font bytes are loaded and validated before input is
read or output is created; an unreadable or invalid file exits with status 1.
Malformed font flags exit with status 2.

Mermaid configuration, front matter, and init directives can select registered
family names, but cannot register paths or URLs. When embedding fonts, the CLI
subsets TrueType, CFF, and CFF2 faces to the glyphs in use.

When a visible character is unavailable in the selected fonts, the CLI warns on standard
error and still writes the SVG. Embedded output uses the primary face's missing glyph.
With `--no-embed-fonts`, the viewer can choose its own fallback.

The CLI also warns about what a diagram sets without an effect on its drawing, such as a
click callback, an edge curve, or a layout that is not available.

## Examples

Render a file to standard output:

```sh
ferrigura pets.mmd > pets.svg
```

Write the SVG to a file:

```sh
ferrigura -o pets.svg pets.mmd
```

Render several files into one directory, each to `<name>.svg`:

```sh
ferrigura --output-dir out/ pets.mmd cats.mmd
```

Read from standard input, and follow the viewer's color scheme:

```sh
cat pets.mmd | ferrigura --scheme auto > pets.svg
```

Give the configuration as a file that holds a JSON object, the object that `initialize` takes:

```sh
ferrigura --config config.json --id pets pets.mmd
```

```json
{ "themeVariables": { "pie1": "#00ff00" } }
```

## Behavior

`--animate` enables a one-time draw effect with speed `1` and one line
at a time in source order. `--animation-speed 1.5` multiplies drawing velocity;
it does not set the whole diagram's duration. Each connection, bar, or sector
eases in and out independently. `--animation-order flow` draws
branches in parallel. Either setting enables animation, so `--animate` is
optional when a speed or order is supplied. Invalid speed or order values are
usage errors. Flowchart, Gantt, mind map, pie (including donut), and XY chart
support this option; other diagram types return a render error. For
charts, `flow` starts independent elements together. See
[draw animation](https://github.com/sebastian-software/ferrigura/blob/main/docs/animation.md) for each type's behavior.

The SVG contains CSS and masks without JavaScript. Reduced motion shows the
complete diagram. Without animation options, output remains unchanged.

Every diagram type is drawn in ferrigura's own look ([flowchart](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/flowchart.md#default-look), [state diagram](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/state.md#default-look), [class diagram](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/class.md#default-look), [ER diagram](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/er.md#default-look), [mindmap](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/mindmap.md#default-look), [pie](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/pie.md#default-look), [XY chart](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/xychart.md#default-look), [quadrant chart](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/quadrant.md#default-look), [gantt](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/gantt.md#default-look), [sequence diagram](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/sequence.md#default-look), [JSON diagram](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/json.md#default-look), [YAML diagram](https://github.com/sebastian-software/ferrigura/blob/main/docs/diagrams/yaml.md#default-look)): hairline outlines, color by a node's role, one calm palette for a series, rounded corners and soft shadows, with roomier nodes and spacing.

`--layout-engine elk` selects ELK Layered for the diagram types that use it.
Small feedback loops can automatically use TALA when a compact grid shortens the routes.
Select `--layout-engine tala` for supported flowcharts.
The installed CLI includes TALA with Cargo's default features.

```sh
printf 'flowchart LR\n A[Input]\n' | ferrigura --layout-engine tala
```

Run `cargo install --locked --no-default-features ferrigura-cli` to build the
CLI without TALA. Run `ferrigura --licenses` to see the layout engine notices
and the corresponding TALA source.

- Several inputs are rendered through one renderer, so the configuration is resolved once. They are rendered in the order given.
- Rendering stops at the first input that fails. The SVGs of the inputs before it are already written.
- With several inputs, an error message starts with the name of the input that failed.
- Each SVG ends with a newline. With several inputs on standard output, the SVGs follow each other with no separator.
- `--output` takes one input. `--output-dir` takes file inputs only, and two inputs with the same file name are refused.
- `-` can be given once.

## Exit codes

| Code | Meaning                                                                                         |
| ---: | ----------------------------------------------------------------------------------------------- |
|    0 | Success, and also `--help` and `--version`.                                                     |
|    1 | Rendering, reading input, or writing output fails. This includes a closed standard output pipe. |
|    2 | An argument is not valid UTF-8, an option or value is unknown or missing, or options conflict.  |

Use `--now 1704067200000` to fix the clock for reproducible Gantt output.
The value is an integer number of UTC milliseconds since the Unix epoch within
±8640000000000000. Without `--now`, the system clock is used.
