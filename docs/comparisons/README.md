# Comparisons

How ferrigura stands next to other renderers of Mermaid's syntax. Each project has a page of its own: what it is, how it differs from ferrigura, and what ferrigura can learn from it. This page holds the overview and the measurements. Facts are from each project's documentation and sources at the version named, as of 2026-10-24; measured values say how they were measured.

| Project                                     | What it is                                                                                     |
| ------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| [Mermaid](./mermaid.md)                     | The original (v12 browser/DOM and v13 DOM-free rewrite)                                        |
| [Pele](./pele.md)                           | An independent, fast renderer of Mermaid's syntax, for Obsidian                                |
| [beautiful-mermaid](./beautiful-mermaid.md) | A popular pure-TypeScript Mermaid renderer with Shiki themes and ASCII output                  |
| [mermaid-rs-renderer](./mmdr.md)            | A fast Rust renderer of Mermaid's syntax with a layout of its own                              |
| [merman](./merman.md)                       | A headless Rust implementation of Mermaid, aimed at its output, with many outputs and bindings |

## Overview

|                        | ferrigura                                                                             | Mermaid 12 & 13                                   | Pele                                                         | beautiful-mermaid                                   | mermaid-rs-renderer                                 | merman                                                             |
| ---------------------- | ------------------------------------------------------------------------------------- | ------------------------------------------------- | ------------------------------------------------------------ | --------------------------------------------------- | --------------------------------------------------- | ------------------------------------------------------------------ |
| Version                | main                                                                                  | 12.4.1 / 13.0.0                                   | 1.13.0                                                       | 1.1.3                                               | 0.3.1                                               | 0.13.0                                                             |
| By                     | Sebastian Software                                                                    | the mermaid-js project                            | kepano, for Obsidian                                         | Luki Labs                                           | Jeremy Huang                                        | Latias94                                                           |
| License                | MIT, EPL-2.0 (ELK), MPL-2.0 (TALA), Apache-2.0 and BSD-3-Clause (llvm-libc, V8, Skia) | MIT                                               | MIT                                                          | MIT                                                 | MIT                                                 | MIT OR Apache-2.0; EPL-2.0 for its ELK port                        |
| Language               | Rust                                                                                  | TypeScript                                        | TypeScript                                                   | TypeScript                                          | Rust                                                | Rust                                                               |
| Runs in                | A library, a CLI and a native Node addon; no browser, no WebAssembly                  | Browser (v12); browser, Node, Deno, workers (v13) | Any JavaScript runtime, browser or server                    | Any JavaScript runtime, browser or server           | A library and a CLI                                 | A library, a CLI, WebAssembly, Node, Python and more               |
| Needs a DOM            | No                                                                                    | Yes (v12); no (v13)                               | No                                                           | No                                                  | No                                                  | No                                                                 |
| API                    | Synchronous, returns the SVG                                                          | Asynchronous (`renderSync` in v13)                | Synchronous, returns the SVG                                 | Synchronous or asynchronous, returns SVG or ASCII   | Synchronous, returns the SVG                        | Synchronous, returns the SVG or another format                     |
| Goal                   | Mermaid's syntax with ferrigura's own look and measures                               | The official Mermaid renderer                     | Mermaid's syntax, its own drawing                            | Modern SVG and ASCII output for common types        | Mermaid's syntax, its own drawing                   | Mermaid's output, without pixel identity                           |
| Diagram families       | 10 of 33, and the JSON and YAML diagrams of Mermaid 13                                          | 33                                                | 33 (those of Mermaid 12.1.0)                                 | 6 (flowchart, state, sequence, class, ER, XY chart) | 23                                                  | 37 by its count, the railroad dialects one by one                  |
| Layout                 | ELK Layered, TALA, cose-bilkent and the tidy tree                                     | ELK, cose-bilkent, fcose, and more                | Its own: layered, compound, lanes                            | Its own layered layout                              | Its own layered layout                              | Mermaid's engines, ported: dagre, ELK Layered, cose-bilkent, fcose |
| Text measurement       | Local registered faces or verified defaults; HarfRust and Chromium-aligned metrics    | DOM `getBBox()` (v12); built-in font tables (v13) | The canvas's `measureText`; an Arial width table without one | Width heuristics in TypeScript                      | The fonts installed on the machine                  | Deterministic heuristics; font files as an option                  |
| Fonts                  | Embedded by default, or supplied by the page for inline SVG                           | The page's                                        | The page's                                                   | External `@import` (`Inter`) or system fallback     | The viewer's                                        | The viewer's                                                       |
| Labels                 | SVG text                                                                              | HTML in `foreignObject` (v12); SVG text (v13)     | SVG text                                                     | SVG text                                            | SVG text                                            | HTML in `foreignObject` by default; SVG text as an option          |
| Colors                 | CSS custom properties with attribute fallbacks; Mermaid's redux themes                | Themes and `themeVariables`                       | CSS custom properties                                        | CSS custom properties; 15+ themes & Shiki support   | Its own `modern` theme by default; Mermaid's themes | Mermaid's themes and `themeVariables`                              |
| Output formats         | SVG                                                                                   | SVG; ASCII/text in v13; PNG/PDF via mermaid-cli   | SVG                                                          | SVG, ASCII / Unicode                                | SVG, PNG                                            | SVG, PNG, JPEG, PDF, ASCII                                         |
| Narrow screens         | Scales the diagram                                                                    | Scales the diagram                                | Adapts the layout                                            | Scales the diagram                                  | Not checked                                         | Not checked                                                        |
| Size, gzip (raw)       | 5.34 MB (11.08 MB), macOS arm64 addon with TALA, fonts separate                       | 1.57 MB (5.5 MB), `mermaid.min.js` (v12)          | 261 kB (702 kB), `pele.js`                                   | Not measured here                                   | Not measured here                                   | Not measured here                                                  |
| Direct dependencies    | 14 crates                                                                             | 23 (v12)                                          | 0                                                            | 0 (runtime)                                         | 9 crates (12 with its default CLI and PNG)          | Not counted here                                                   |
| Median, benchmark run  | 0.16 ms, through a reused renderer                                                    | 15.45 ms (v12 in Chromium)                        | 0.07 ms                                                      | Not measured here                                   | Not measured here                                   | Not measured here                                                  |

The addon size comes from `cargo build --locked --profile release-node -p ferrigura-node --features tala` on macOS arm64, compressed with Node's `gzipSync` at level 9. The CLI and Node.js share a separate verified default font package (2,596,933 bytes of JSON). Hosts can instead supply local bytes or files and explicit fallback faces. Matching viewer layout requires glyph coverage; uncovered characters are measured with the primary missing glyph, but the viewer may substitute a system font. Additional script layout needs its own verification ([font inputs](../fonts.md)).

The native addon includes its text engine. Mermaid and Pele rely on the host for text rendering. The timing figures in both tables describe the benchmark build below. The merman and mermaid-rs-renderer entries come from their documentation and sources.

## Render time

The [benchmark](../../tools/port/compare-bench.ts) reads 105 `pr-check` inputs from 11 folders covering ten types. State diagrams have two folders. All three renderers produced output for every input. The table shows milliseconds per diagram after warm-up. For each input we take the median of 30 renders (10 for Mermaid), then report the median and nearest-rank 90th percentile across inputs.

The run used ferrigura at `ac58c251` with the `release-node` profile, all types and TALA compiled in, the default layout engine, and local font fixtures. The two addon columns compare `render` with a reused `Renderer`. Pele 1.9.0 ran in Node and Chromium, Mermaid 12.2.0 in Chromium. The machine was an Apple M1 Ultra with macOS 27.2.1, Node 24.24.0 and Chromium 159.0.8154.6. The benchmark file lists the build and run commands.

| Across 105 fixtures | ferrigura | ferrigura (Renderer) | Pele (Node) | Pele (Chromium) | Mermaid (Chromium) |
| ------------------- | --------: | -------------------: | ----------: | --------------: | -----------------: |
| Median              |      0.17 |                 0.16 |        0.07 |           < 0.1 |              15.45 |
| 90th percentile     |      0.47 |                 0.48 |        0.21 |            0.20 |              44.70 |

Chromium's 0.1 ms timer resolution limits the measurement of Pele in the browser.

| Fixture folder | Inputs | ferrigura | ferrigura (Renderer) | Pele (Node) | Mermaid |
| -------------- | -----: | --------: | -------------------: | ----------: | ------: |
| flowchart | 11 | 0.19 | 0.19 | 0.14 | 24.25 |
| sequence | 10 | 0.14 | 0.14 | 0.07 | 15.48 |
| class-diagram | 9 | 0.22 | 0.22 | 0.07 | 35.85 |
| state-diagram | 10 | 0.36 | 0.37 | 0.11 | 33.48 |
| state-diagram-v2 | 10 | 0.24 | 0.24 | 0.08 | 23.12 |
| er-diagram | 10 | 0.14 | 0.14 | 0.07 | 18.23 |
| gantt | 11 | 0.17 | 0.17 | 0.11 | 4.80 |
| pie | 10 | 0.03 | 0.03 | 0.02 | 2.85 |
| mindmap | 4 | 0.14 | 0.14 | 0.04 | 23.80 |
| xychart | 10 | 0.31 | 0.33 | 0.05 | 7.80 |
| quadrant-chart | 10 | 0.06 | 0.06 | 0.03 | 5.68 |

The renderers do different work. ferrigura embeds a font subset, Mermaid lays out and measures in the page, and Pele in Node estimates text widths and draws a simpler layout.

## Where the time goes

A CPU profile of each shows where the time goes (profiles of 2026-10-17 and 2026-10-18, before the run above). In Mermaid, and in ferrigura before step 2 of [decision 0008](../decisions/0008-canonical-model-and-typed-views.md), much of the time went to the configuration, not to drawing:

- **Mermaid** (Chromium's profiler, 475 renders of the `pr-check` fixtures of ten types): 57 percent of the time is in `assignWithDepth`, the deep merge that `getConfig()` runs to hand out a fresh copy of the whole configuration, theme variables included, every time a renderer, shape or label asks for it. Then ELK and the other layouts (17 percent), DOMPurify (10), style and layout work of the browser (6), and the DOM measurement (`getBBox()` and the like, with the layout it forces: 4). So measuring text with a canvas, as Pele does, would save Mermaid a few percent; handing out the configuration without a deep copy per call would save more than half.
- **ferrigura** (macOS `sample`, 12 seconds of small pie renders through one `Renderer`, 0.13 ms each, with no directive): the configuration no longer shows in the profile. Before step 2, 63 percent of the time of such a render was in `prepare`, which merged the layers (`effective`) and read the typed view (`typed`) on every call. The render now takes the resolved configuration as it is, and about half of its samples are in the text crate, embedding the subset of the default faces that the labels use (the skera subsetter), which each SVG needs to be self-contained. A text with a directive or a configuration block merges it on top on its first render; the renderer keeps the result for the next.
- **Pele** was not profiled here. It has no DOM, no theme to compute and no configuration of that size to merge (its page), which is where the other two spend their time.

## Adding a comparison

Add a page named after the project with the sections of the others (what it is, how it differs from ferrigura, what ferrigura can learn from it), a row in the table at the top and a column in the overview, and run the benchmark with it when it can render the same fixtures. Name the version and the date of every fact.
