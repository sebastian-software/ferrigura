# JSON diagram

A JSON diagram draws a document as boxes of keys and values, with a line from each nested value to its own box. It starts with the keyword `json` (or `json-beta`) on a line of its own. ferrigura parses it with a hand-written parser (`crates/ferrigura-syntax/src/json/`) after the grammar of Mermaid 13 (`packages/diagram-json`), the first version that has the type, and draws it with a renderer and a tree layout of its own (`crates/ferrigura-render/src/json/`). The [YAML diagram](./yaml.md) draws a YAML document in the same way.

```text
---
title: Fruits
---
json
classDef hot fill:#fff5ad,stroke:#ca8a04,color:#422006
class fruits[1] hot
fruits[0]@{ view: collapsed }
{
  "fruits": [
    { "name": "Apple", "color": "#FF0000", "details": { "type": "Pome" } },
    { "name": "Banana", "color": "#FFFF00", "details": { "type": "Berry" } }
  ]
}
```

## Syntax

The text is the header, one JSON value, and statements before or after the value, each on a line of its own.

| Statement                                           | Meaning                                                                               |
| --------------------------------------------------- | ------------------------------------------------------------------------------------- |
| `direction LR`                                      | Where the boxes under a box are: `LR` (the default), `RL`, `TB` or `TD`, or `BT`      |
| `accTitle: …`, `accDescr: …`                        | The accessible title and description                                                  |
| `classDef hot fill:#f96,stroke:#333`                | Defines a class, or several (`classDef a,b …`); a second `classDef` adds to the first |
| `class fruits[0],owner hot`                         | Gives a class to the values at the paths                                              |
| `style owner.name color:#b91c1c`                    | Gives styles to the value at one path                                                 |
| `fruits[2]@{ view: collapsed }`, `… view: expanded` | Folds an object or an array, or keeps it open below the depth that the settings fold  |

A path is written as the headers of the boxes are: `key`, `key[0].other`, `["a key"]` for a key that is not an identifier, and `$` for the document. Where an object repeats a key, a path names the first one.

A comma ends a declaration, except in the brackets of a function: `rgb(1, 2, 3)` is one value, and a pattern of dashes needs blanks, `stroke-dasharray:5 2`. The name of a class is at most 200 characters long.

- **The value is strict JSON** (RFC 8259): no comments, no comma after the last entry, no single quotes. It is read as written: a `%%` comment, a directive, an entity code or an `<br>` in one of its strings is text. Numbers keep their spelling, so `1.50` stays `1.50`.
- **Comments and directives** can stand among the statements.
- **Errors** are at their place in the source and say what the parser expected. Objects and arrays nest at most 256 levels.
- **Warnings** name a key that an object repeats and a path that names nothing, or nothing that folds.

## What is drawn

- **An object or an array is a box** with a header and one row for each entry: the key, or the index, and the value. The document's box has the front matter's `title` as its header, or none.
- **A nested value** shows how much it holds, `{2 keys}` or `[3 items]`, and a line leads from its row to its own box, which has the key as its header. An empty value stays in its row as `{ }` or `[ ]`.
- **An array whose items are all objects or arrays that are not empty has no box of its own.** Its row leads to one box for each item, with the headers `fruits[0]`, `fruits[1]` and so on.
- **A folded value** has no box, and its row carries a mark. An item of such an array that is folded by its own statement stays as its header with the mark. `json.collapseDepth` folds every box deeper than the depth, the document's box being depth 0; `view: expanded` keeps a value and all under it open. The document itself is never folded.
- **A string that is a color**, `#rgb` or `#rrggbb`, has a swatch before it.
- **Texts** keep their blanks. A character that a line cannot hold is drawn as its JSON escape (`\n`, `\t`, `\u0001`). A text wider than `json.maxValueWidth` wraps at blanks, and a word wider than that is broken. This holds for keys and headers as well.
- **Classes and styles on a value with a box** apply to the box: `fill`, `stroke` and the other properties of the outline, and `color`, `font-weight`, `font-style`, `font-size` and `text-decoration` for all of its texts. On a value without one (a scalar, an empty or folded value, or an array with a box for each item) they apply to its row, whose fill and outline are a band behind it. `classDef default` is under the classes of every box. Later declarations win. `none` as a `fill` or `stroke` paints nothing.
- **These values are read**, as CSS writes them: colors by name, as `#rgb` to `#rrggbbaa` or by a function (`rgb()`, `hsl()`, `hwb()`, `lab()`, `lch()`, `oklab()`, `oklch()`, `color()`, `color-mix()`, `light-dark()`); numbers and lengths, also of `calc()`, `min()`, `max()` and `clamp()`; and `var()` with a name of ASCII letters, digits, `-` and `_`. `font-size` is 1 to 200 pixels, `font-weight` a word or a whole number, and `font-style` a word, because the texts are measured. Any other value, and one that is longer than 200 bytes, is left out, so the declaration before it stays.

## Settings

| Setting              | Default | Meaning                                                                |
| -------------------- | ------- | ---------------------------------------------------------------------- |
| `json.maxValueWidth` | 300     | The widest a text may be, in px, before it wraps                       |
| `json.collapseDepth` | None    | The deepest box that is drawn; the deeper ones are folded              |
| `json.useMaxWidth`   | `true`  | Whether the drawing scales with the space it gets, up to its own width |

## Default look

ferrigura draws a JSON diagram in its own look ([0023](../decisions/0023-the-default-rendering.md)): the boxes are the cards of the [ER diagram](./er.md#default-look), with a tinted header, a hairline outline and no shadow. JSON and YAML cards use 16 px text, 16 px of horizontal padding and rows at least 32 px tall. Headers use weight 600 with 12 px above and below the text. An explicit `themeVariables.fontSize` takes precedence over `fontSize`, and both override the default.

| Element         | Default                                                                                                   | Theme variables                                                           |
| --------------- | --------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| Boxes           | `mainBkg`, with an outline from `nodeBorder` and the header's fill                                        | `jsonBoxBkg`; `jsonBorder0` to `jsonBorder11` by depth                    |
| Headers         | 15% blue over the box's fill, as in an ER diagram; in a box with a `fill` of its own, 15% of its `stroke` | `jsonHeaderTextColor`; `jsonHeaderBkg0` to `jsonHeaderBkg11` by depth     |
| Keys            | `nodeTextColor`; an index is muted                                                                        | `jsonKeyColor`                                                            |
| Values          | Strings green, numbers blue, `true` and `false` brown, `null` muted and italic                            | `jsonStringColor`, `jsonNumberColor`, `jsonBooleanColor`, `jsonNullColor` |
| Nested values   | Muted                                                                                                     | `jsonSummaryColor`                                                        |
| Lines and ports | `lineColor`, 1.5 px, without an arrowhead                                                                 | `jsonEdgeColor`                                                           |
| Folding mark    | Muted                                                                                                     | `jsonCollapsedColor`                                                      |
| Swatches        | A border from `nodeBorder`                                                                                | `jsonSwatchBorder`                                                        |
| Between rows    | Nothing                                                                                                   | `jsonRowSeparator`                                                        |

A variable of the table's last column that is not set has no value of its own, so the elements follow the shared colors of the theme. The colors by depth start over after twelve depths.

## Model

`JsonDiagram` (`crates/ferrigura-model/src/json.rs`), version 3, with these fields:

- `title`, `accTitle`, `accDescr`: the texts of the front matter and the statements, `""` when absent.
- `direction`: `LR`, `RL`, `TB` or `BT`; `TD` is `TB`.
- `classes`: the `classDef` statements as `{ ids, styles }`, in source order.
- `root`: the document. A value is `{ content, classes, styles, view }`; the last three are there only when a statement names the value. `content` is `"null"` or an object with one key, the kind of the value: `boolean`, `number` (the text of the number), `string`, `array` (a list of values) or `object` (a list of `{ key, value }`, repeated keys included).

What the statements say is on the values that their paths name, so a renderer needs no paths.

## Layout

The boxes are a tree, and the layout (`layout.rs`) is a tidy tree drawing of its own and not a call of a layout engine ([0030](../decisions/0030-the-json-diagram-is-a-tree-of-boxes.md)).

- **Depths are columns** (or rows, in the vertical directions): the boxes of one depth start at the same place, which leaves a channel between two depths for the lines.
- **Boxes keep the order of the document** across. The trees under a box are packed as closely as their boxes allow at every depth, and then move as close to the rows that lead to them as they can without passing each other. The sum of the distances is the least one, so in every group of trees that moves as one, the line of the middle tree is straight.
- **Lines do not cross.** They leave and arrive in the same order. In a channel, of two lines that go down side by side the upper one turns later, and of two that go up the lower one does. The channel grows with the number of lines side by side, up to 200 px of lines, after which they move closer together. The line of an array with a box for each item is one trunk with branches.
- **In the vertical directions** a line leaves its row at the side and passes the box. To the boxes below, all but the last line pass on the left, and to the boxes above, all but the first one on the right; this is the one arrangement of the sides in which none crosses another. The layout keeps room for these lines beside the box.

The time grows with the number of values times the depth of the document at most.

## Differences from Mermaid

- Mermaid colors the header and the outline of a box by its depth and draws a line between two rows. The look is ferrigura's own ([0023](../decisions/0023-the-default-rendering.md)): every box has the same neutral colors, and there are no lines between rows. The theme variables of Mermaid's JSON diagram apply when they are set, and only then.
- Mermaid can fold and open boxes in the page and can draw the diagram as text. ferrigura draws the state that the text gives, as SVG.
- The header of an item repeats the name of its array. ferrigura cuts that name after 120 characters, so that a long key above many items does not make the drawing many times as large as the text; Mermaid repeats it whole.
- `look: handDrawn` is not drawn ([ARCHITECTURE.md](../ARCHITECTURE.md)).
- Labels are SVG text; there are no HTML labels ([0009](../decisions/0009-svg-text-labels.md)).

## Known gaps

- `font-family` and the properties that space letters or words have no effect in a class or a style.
- A class or a style reads fewer values than CSS has. Left out are, for example, a color from another one (`rgb(from red r g b)`), `contrast-color()`, `color-mix()` without its space or with more than two colors, the constants of `calc()`, the words that every property takes (`inherit`, `unset`), and a value with a comment. `!important` is read and does not change which declaration wins.
- The [draw animation](../animation.md) does not support the type.
- Scripts the default faces do not cover (CJK, kana, Arabic) need a registered fallback font ([0010](../decisions/0010-text-measurement-and-fonts.md)).

## Checking it

- The fixtures under `e2e/diagrams/json/` are those of Mermaid, and `tools/port/geometry/probes/json/` holds ferrigura's own; both are pinned in the snapshots (`crates/ferrigura/tests/snapshots/svg.tsv`).
- `crates/ferrigura-syntax/tests/json_spec.rs` ports the specs of the parser (`parse.spec.ts`, `classes.spec.ts`, `fold.spec.ts`), and `crates/ferrigura-render/tests/render_json.rs` checks the SVG: that boxes keep apart, that no line crosses a box or another line, and what the settings, classes and folds change. The conformance suite of Mermaid holds the verdicts of Mermaid 12 and so has no JSON texts.
