# beautiful-mermaid

[beautiful-mermaid](https://github.com/lukilabs/beautiful-mermaid) is a pure-TypeScript renderer of Mermaid syntax by Luki Labs, MIT-licensed and published as the npm package `beautiful-mermaid` (version 1.1.3). It renders Mermaid diagrams to SVG or terminal ASCII/Unicode art with zero DOM dependencies and built-in Shiki theme support.

## What it is

beautiful-mermaid targets clean visual defaults without a browser: it parses a focused subset of Mermaid syntax in TypeScript, runs its own synchronous layout, and emits SVG styled with CSS custom properties (`--bg`, `--fg`, and derived theme tokens) or ASCII/Unicode box art for terminals. It ships with 15+ built-in themes and accepts any Shiki / VS Code color theme directly.

As of version 1.1.3, beautiful-mermaid supports six diagram types: flowcharts, state diagrams, sequence diagrams, class diagrams, ER diagrams and XY charts. It does not support gantt charts, mindmaps, pie charts or quadrant charts. Its SVG output references external Google Fonts (`Inter`) with a `system-ui, sans-serif` fallback rather than embedding font subsets.

## How it differs from ferrigura

| Topic            | beautiful-mermaid                                                              | ferrigura                                                                                                   |
| ---------------- | ------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------- |
| Goal             | Modern SVG and ASCII output for common Mermaid types in JavaScript             | Mermaid's syntax with ferrigura's own look, measures and embedded fonts in Rust                             |
| Diagram types    | 6 (flowchart, state, sequence, class, ER, XY chart)                            | 10 (adds gantt, mindmap, pie and quadrant)                                                                  |
| Layout           | Its own TypeScript layout                                                      | ELK Layered, cose-bilkent, the tidy tree and optional TALA                                                  |
| Text measurement | Width heuristics in TypeScript                                                 | Local registered faces or verified defaults; HarfRust and Chromium-aligned metrics                          |
| Fonts            | External `@import` (`Inter`) with system fallback; no embedded subsets         | Embedded subsets by default, or name-only for inline SVG                                                    |
| Labels           | SVG text                                                                       | SVG text                                                                                                    |
| Themes           | 15+ built-in themes, Shiki/VS Code themes, CSS custom properties               | CSS custom properties with attribute fallbacks; Mermaid's redux themes and `accentColor`                    |
| Output           | SVG, ASCII / Unicode                                                           | SVG                                                                                                         |
| Runs in          | Any JavaScript runtime (browser, Node.js, edge), zero DOM                      | Rust: a library, a CLI and a native Node addon; no browser, no WebAssembly                                  |
| License          | MIT                                                                            | MIT; ported parts under EPL-2.0 (ELK), MPL-2.0 (TALA), Apache-2.0 and BSD-3-Clause                          |

## What ferrigura can learn from it

- First-class theme adapters (such as mapping Shiki or editor palettes into `themeVariables`) make it effortless to match a documentation site's existing code blocks.
- Terminal ASCII/Unicode output is a compact companion format for CLI previews where SVG is unavailable.
