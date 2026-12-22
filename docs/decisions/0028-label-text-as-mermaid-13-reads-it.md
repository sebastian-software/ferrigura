# 0028 Label text as Mermaid 13 reads it

**Scope:** how the text of a label is read before it is drawn: character references, the tags that format text, written line breaks, Markdown and the comma pieces of a style value. It does not cover how a label is measured, wrapped or placed, which [0009](./0009-svg-text-labels.md) and [0010](./0010-text-measurement-and-fonts.md) describe, nor how a parser cuts a label out of the diagram text, which stays as Mermaid 12.4.1 parses it ([0007](./0007-hand-written-parsers.md)).

## Decision

Where Mermaid 13 reads label text differently from 12.4.1, ferrigura reads it as Mermaid 13 does (`packages/core/src/text`). The drawing stays ferrigura's own ([0023](./0023-the-default-rendering.md)).

- **One reader.** `ferrigura_syntax::label` ports `entities.ts`, `label-source.ts` and the inline and line rules of `label.ts`. The unified renderer reads every label through it, and the other renderers use its parts.
- **Character references.** The 70 names of Mermaid 13's table are decoded, with and without `#…;` (`#colon;`, `&percnt;`); the 20 legacy names also without `;`; numeric references with or without `;`. Any other name stays as written (`#bogus;`, `&alpha;`).
- **Tags.** `<b>`/`<strong>` draw bold, `<i>`/`<em>` italic, `<u>`/`<ins>` underlined, `<s>`/`<strike>`/`<del>` struck through, and `<sub>`/`<sup>` smaller below or above the baseline (D566, D710). A tag holds until it is closed, across the lines of the label. `<br>` breaks the line, and any other tag is drawn as written.
- **Line breaks.** A written `\n` breaks the line in every type, outside `$$…$$`.
- **Markdown.** A label is Markdown when the parser marked it, when it is a quoted Markdown string (``"`…`"``), or when `markdownAlwaysOn` is on. The key is read per type, then at the top level, then from the type's default: on for state, ER and mindmap, off for flowchart and class. Markdown reads emphasis, code spans, backslash escapes and list items (`•`, `◦`).
- **Style values.** The pieces of one `style`, `classDef` or `linkStyle` value split at a comma are joined back when the piece before is a function with an open parenthesis or a `font-family` list (`joinStyle`, D706).

## Why

The owner chose to follow Mermaid 13 where the two versions disagree on reading: Mermaid 13 reads every label with one handler, and its rules are the ones users of current Mermaid write for. Reading text as 12.4.1 did would keep the inconsistencies 13 removed, such as `\n` breaking a line in one type and drawn literally in the next.

Weighed and not chosen: keeping 12.4.1's reading everywhere (it drifts further from what users write), and porting 13's whole label layout (the layout is ferrigura's own, and the measures of [0010](./0010-text-measurement-and-fonts.md) stay).

## Consequences

- The ported 12.4.1 specs keep testing the parsers and DBs. Tests of the reading live next to them, with Mermaid 13's own fixtures as inputs (`crates/ferrigura/tests/label_text.rs`, `ferrigura_syntax::label`), and do not count toward the spec coverage of [diagrams/](../diagrams/README.md). The checks against 12.4.1's recorded `createText` skip the cases where 13 reads differently (`labels_chromium.rs`).
- A run of text carries its decorations and its place on the line (`ferrigura_text::TextFormat`): underline and strike-through are the run's `text-decoration`, which a viewer draws from the face's `post` and `OS/2` tables, and a sub- or superscript takes its size and shift from the face's `OS/2` table, falling back to Mermaid 13's size divided by 1.2, 0.3 em down and 0.4 em up. Mermaid 13 reads no `~~` strike-through, so it is drawn as written. A code span is drawn in the monospace family, as Mermaid 13 draws its `Mono` runs, and the space before it stays in the text face; links and images are drawn as written. Sequence diagrams break a line at a written `\n` and keep tags, Markdown and typed references as written. The charts (pie, gantt, XY chart, quadrant) decode references and read a label as Mermaid 13's charts do: `<br>` and a written `\n` break the line, tags style the runs, and a Markdown string (backticks inside quotes) is read as Markdown. One writer draws these labels for all four charts; a label that reads as one plain line keeps the chart's own single-line text.
- The DB's sanitizer still removes what 12.4.1's DOMPurify removed, because the ported DB specs pin it.

## Related

[0007](./0007-hand-written-parsers.md), [0009](./0009-svg-text-labels.md), [0010](./0010-text-measurement-and-fonts.md), [0015](./0015-differential-testing.md), [0023](./0023-the-default-rendering.md), [flowchart labels](../diagrams/flowchart.md#labels).
