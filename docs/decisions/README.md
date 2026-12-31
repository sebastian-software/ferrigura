# Decisions

Each record holds one decision that shapes ferrigura: what it covers, what it decides, why, and what follows from it. The records are living documents. When a decision changes, its record is edited in place; when a decision no longer holds, its record is deleted and its number is not reused. There are no dates, statuses or change logs in a record: what it says is what holds today.

A record has this outline:

- **Scope:** what the decision covers and, as explicitly, what it does not cover.
- **Decision:** the rule, worded so that it can be checked where possible.
- **Why:** the reasons, and the options that were weighed and not chosen.
- **Consequences:** what follows for the code, the tests and the users.
- **Related:** other records and the [learnings](../LEARNINGS.md) behind it.

A new decision that is hard to reverse gets the next free number. Code comments cite a record by its number, such as `decision 0009`.

## Project

| Record                                    | Decision                                                                                     |
| ----------------------------------------- | -------------------------------------------------------------------------------------------- |
| [0001](./0001-us-english.md)              | Code, documentation and commit messages are written in US English                            |
| [0002](./0002-glossary.md)                | The domain terms and the words to avoid                                                      |
| [0003](./0003-conventional-commits.md)    | Commit messages follow Conventional Commits; `feat` and `fix` are for what the packages show |
| [0004](./0004-one-version-one-release.md) | All crates and npm packages share one version, one changelog and one tag                     |
| [0005](./0005-quality-gates.md)           | Every change keeps the whole suite green, and output changes are deliberate                  |
| [0022](./0022-stable-public-api.md)       | The 1.x promise covers the documented facade, plugins, CLI, and npm package                  |

## Architecture

| Record                                            | Decision                                                                                                              |
| ------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| [0006](./0006-rust-only-no-browser.md)            | Rust only, with no browser at run time                                                                                |
| [0007](./0007-hand-written-parsers.md)            | Hand-written parsers; Mermaid's grammars are the specification                                                        |
| [0008](./0008-canonical-model-and-typed-views.md) | A canonical model per diagram type; the configuration is resolved once and read through typed views                   |
| [0009](./0009-svg-text-labels.md)                 | Labels are SVG text, not HTML in `foreignObject`                                                                      |
| [0010](./0010-text-measurement-and-fonts.md)      | Text uses registered or verified default fonts, embedded by default                                                   |
| [0011](./0011-themes-as-css-variables.md)         | Themes are CSS custom properties with attribute fallback                                                              |
| [0012](./0012-layout-engines-ported-exactly.md)   | Layout engines and browser arithmetic are ported to give the same numbers                                             |
| [0013](./0013-licenses-of-ported-code.md)         | Ported code keeps its source's license, in a crate of its own when it differs                                         |
| [0018](./0018-deterministic-output.md)            | Repeatable renders on a fixed build and target, with cross-target checks on selected cases                            |
| [0020](./0020-diagram-types-as-plugins.md)        | Diagram types are plugins of the renderer; a program links only the types it registers                                |
| [0021](./0021-optional-svg-draw-animation.md)     | Supported diagrams can carry optional, script-free draw animation with length-based speed and per-section easing      |
| [0023](./0023-the-default-rendering.md)           | The default rendering draws every type in ferrigura's own look with its own measures, through the same layout engines |
| [0024](./0024-a-fixed-list-of-diagram-types.md)   | ferrigura draws a fixed list of twelve diagram types and names any other type in its error                               |
| [0025](./0025-tala-pilot.md)                      | The TALA pilot compares measured flowcharts with ELK and keeps the Rust port in an isolated MPL-2.0 crate             |
| [0026](./0026-tala-selection.md)                  | Automatic and explicit TALA selection, its Rust feature and release notices                                           |
| [0027](./0027-layout-stages.md)                  | The renderer owns layout stages around the ELK port                                                                  |
| [0028](./0028-label-text-as-mermaid-13-reads-it.md) | Label text is read as Mermaid 13 reads it: references, formatting tags, written line breaks, Markdown and style commas |
| [0029](./0029-embedded-diagrams.md)               | A block of a flowchart or a state diagram draws another diagram, which is read on its own and takes the configuration of the one around it |
| [0030](./0030-the-json-diagram-is-a-tree-of-boxes.md) | The JSON and the YAML diagram of Mermaid 13 are drawn as trees of boxes, with a renderer and a layout of their own |

## Verification

| Record                                 | Decision                                                                                                         |
| -------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| [0015](./0015-differential-testing.md) | Ported specs, layout corpora, TALA parity, browser font checks, visual regression, and snapshots verify ferrigura |

## Distribution

| Record                                  | Decision                                                                            |
| --------------------------------------- | ----------------------------------------------------------------------------------- |
| [0016](./0016-npm-packages-via-napi.md) | Node.js gets a native addon built with napi-rs, in one facade and platform packages |
