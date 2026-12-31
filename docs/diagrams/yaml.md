# YAML diagram

A YAML diagram draws a YAML document as the [JSON diagram](./json.md) draws a JSON document: as boxes of keys and values, with a line from each nested value to its own box. The aliases of YAML get lines too, to the box that they refer to. It starts with the keyword `yaml` (or `yaml-beta`) on a line of its own. ferrigura parses it with a hand-written parser (`crates/ferrigura-syntax/src/json/yaml.rs`, `crates/ferrigura-syntax/src/yaml.rs`) after the grammar of Mermaid 13 (`packages/diagram-json`), the first version that has the type, and draws it with the renderer of the JSON diagram.

```text
---
title: Services
---
yaml
classDef hot fill:#fff5ad,stroke:#ca8a04,color:#422006
class web.ports hot
defaults: &defaults
  restart: always
  logging: { driver: json-file }
web:
  image: nginx:1.27
  ports: [80, 443]
  <<: *defaults
worker:
  command: |
    ./migrate
    ./work --queue mail
  <<: *defaults
```

This page has only what differs from the JSON diagram, whose page has the rest: the statements, the paths, the classes and styles, the settings (`json.maxValueWidth`, `json.collapseDepth`, `json.useMaxWidth`), the theme variables and the layout of the boxes.

## Syntax

The text is the header, statements, and one YAML document that goes to the end of the text.

- **Statements stand before the document.** The first line that is none of a statement, a comment and a directive starts the document, and from there on everything is YAML: `%%` is text, and `#` starts a comment. A line with a colon after its first word is an entry and not a statement, so `direction: TB` starts the document. A `---` starts it as well, for a document whose first line would be a statement.
- **The document is one of YAML 1.2** with the scalars of its JSON schema: `true`, `null`, `~`, `52`, `1.0`, `0x1F` and `.inf` are values of their own, and `yes`, `1_000` and `2024-01-31` are strings. Numbers keep their spelling, and so do keys: `1.0: a` has the key `1.0`. Anchors, aliases, flow collections, block scalars and comments have their usual meaning. Mappings and sequences can nest at least 98 levels deep: the parser stops at a depth of 100, which also counts the values in them.
- **A tag (`!name`), a complex key (`? key`) and a second document are errors.** `---` and `...` can stand around the one document, each on a line of its own.
- **`<<` is an ordinary key.** The row shows the alias, and nothing is merged.
- **Errors** are at the place where the author has to change something: a bracket or a quote that is never closed is reported where it opens.
- **Warnings** name a key that a mapping repeats and a path that names nothing, or nothing that folds. A path does not go through an alias: it names what stands in the text.

## What is drawn

A mapping is drawn as an object and a sequence as an array. Three things are of YAML alone:

- **The text of a `|` block keeps its lines.** The blank lines at its end are left out, except those that `|+` keeps. All other strings, also those of a `>` block, are drawn on one line that wraps, with a `\n` where the text has a line break.
- **An alias of a scalar** shows the value with the name behind it, `5432 (*port)`. So does an alias of an empty mapping or sequence.
- **An alias of a mapping or a sequence** shows its name, `*defaults`, and a dashed line leads from its row to the box that has the anchor, or to the box of each item of a sequence that has no box of its own. The value is not drawn a second time, so a document in which a value refers to itself, or to what it stands in, has an ordinary drawing. An alias of a folded value has no line, since there is no box; a folded item of a sequence still has its header, and so a line.

## Default look

The look is that of the [JSON diagram](./json.md#default-look). The line of an alias has the color and the width of the other lines and the dashes `5 4`; its row has a port, and its name is muted, as `{2 keys}` is.

## Model

The model is `JsonDiagram` (`crates/ferrigura-model/src/json.rs`), that of the [JSON diagram](./json.md#model), with two more kinds of `content`:

- `literal`: the text of a `|` block.
- `alias`: `{ name, target }`. The target is `{ content }`, a copy of the scalar or of the empty collection; `{ value }`, the number of a value of the document, counted in source order from the document itself, which is 0; or `"key"` for a collection that stands in a key and has no place in the document.

A later anchor with the same name replaces the earlier one for the aliases after it.

## Layout

The boxes are where the [JSON diagram](./json.md#layout) puts them, with more room between two depths for the lines of the aliases (`crates/ferrigura-render/src/json/alias.rs`). These lines do not move a box to another place in the order.

- **One line for each value.** All aliases of a value share a line, which enters the box beside the line from its row. The aliases that are less deep than the value enter at the same side as that line, and the others at the opposite side. So a value that many aliases use has two lines at most.
- **No line of an alias runs through a box or along another line.** It runs between two depths, and passes a depth in the gap between two of its boxes. It can cross other lines, always at a right angle.
- **Tracks.** Next to the boxes of each depth there are tracks for these lines, 10 px apart, or as close as 5 px when they would take more than 200 px. Lines that are not side by side share a track.

## Differences from Mermaid

- The [differences of the JSON diagram](./json.md#differences-from-mermaid) hold here too.
- Mermaid draws one line for each alias. In ferrigura the aliases of a value share one line for each side.
- Mermaid makes a key a JavaScript string, so `1.0` is `1` and `0x1F` is `31`. ferrigura draws it as written.
- Mermaid drops the keys `__proto__`, `constructor` and `prototype`. ferrigura draws them.
- Mermaid allows 64 levels of nesting. ferrigura allows 100.

## Known gaps

The [gaps of the JSON diagram](./json.md#known-gaps) hold here too.

## Checking it

- The fixtures under `e2e/diagrams/yaml/` are those of Mermaid, and `tools/port/geometry/probes/yaml/` holds ferrigura's own; both are pinned in the snapshots (`crates/ferrigura/tests/snapshots/svg.tsv`).
- `crates/ferrigura-syntax/tests/yaml_spec.rs` ports the specs of the parser (`yaml.spec.ts`, `yaml-statements.spec.ts`, `anchors.spec.ts`), and `crates/ferrigura-render/tests/render_json.rs` checks the SVG with documents of random shape: that no line runs through a box or along another line, and that every alias has its line. The conformance suite of Mermaid holds the verdicts of Mermaid 12 and so has no YAML texts.
