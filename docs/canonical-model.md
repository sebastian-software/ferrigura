# Canonical model

The canonical model is the JSON form of a parsed diagram, as serde writes the model that a Rust parser produces. The Rust structs live in [`crates/ferrigura-model`](../crates/ferrigura-model/); this page fixes the conventions they follow, and their doc comments refer here.

The model is ours, not a dump of the JS DB: where the DB holds something that the input does not contain, or that only rendering needs, the model leaves it out. The rules below say which, and why.

## Shape

- Every model has `"version": 3`, the constant `CANONICAL_VERSION`. It changes when a field is added, removed or changes meaning; the change is described in this page before the code changes.
- Keys are camelCase (`showData`, `accTitle`, `accDescr`), as serde writes them with `rename_all = "camelCase"`.
- Strings are always present. An absent header text is `""`, not `null`, because the DB defaults to `''`.
- Numbers are JSON numbers.
- The key order of an object carries no meaning, except where the model keeps JavaScript's key order (the links of a sequence actor, see [Sequence](#sequence)).

## Text

The text of a value is what the grammar's value rules return from the source, and nothing more:

1. **Line breaks.** CRLF and CR become LF before anything else, in the reference's `cleanupText` and in `preprocess.rs`.
2. **HTML attribute quotes.** Inside a tag, `="x"` becomes `='x'`, as the reference's `cleanupText` does before parsing. The canonical text contains the rewritten form, because it is what the grammar sees.
3. **Strings.** Quotes are removed and escapes resolved as Langium's default value converter does: `\b \f \n \r \t \v \0`, and any other escaped character stands for itself.
4. **Single-line header values** (`title`, `accTitle:`, `accDescr:`) are trimmed, and each run of two or more spaces or tabs becomes one space.
5. **Block `accDescr { … }`** loses the leading whitespace of each line, the trailing whitespace of each line, collapses runs of blanks, and collapses runs of two or more line breaks into one line break. The order is that of the reference's converter.
6. **Markup is raw.** `<br>`, `<b>`, `&`, `&amp;` and every other character stay as written, except the flowchart's node, edge and subgraph texts, which hold the sanitized text (see Sanitization). Escaping for SVG is the renderer's job, and labels are text in SVG ([0009](./decisions/0009-svg-text-labels.md)).

### Sanitization

The reference's DB setters pass every text through DOMPurify (`sanitizeText`). DOMPurify returns text that has no `<` unchanged (its fast path, `purify.es.mjs` 2250), so the DB value of `AT&T` is `AT&T`. Text with markup is serialized as HTML: `AT&T <b>bold</b>` becomes `AT&amp;T <b>bold</b>`, and script tags are removed.

The flowchart DB keeps that step, because its layout data (`getData`) carries the sanitized texts: the node text of a bracket or text label, the edge text and the subgraph title follow Mermaid's sanitization. The Rust DB applies [`sanitize.rs`](../crates/ferrigura-syntax/src/sanitize.rs), a pure port of the part of DOMPurify 3.4.12 that these texts reach. The `@{ label }` text is not sanitized.

For header texts, the DB applies two whitespace rules:

- `accTitle`: leading whitespace removed (`^\s+`);
- `accDescr`: whitespace after each line break removed (`\n\s+` becomes `\n`).

## Numbers

A JSON number is read to the exact double that JavaScript reads from the same text. The default parser of `serde_json` is not correctly rounded and can be a few ulps off, which changes the last digit of a layout coordinate or a trace value. The workspace therefore enables its `float_roundtrip` feature in the root `Cargo.toml`, and every crate inherits it. The layout inputs and the reference outputs both go through the same reader, so both are exact.

When a value is written back, it is written with the shortest representation that reads back to the same double, which is what JavaScript prints. Nothing else rounds a number on the way.

JSON has no `NaN` and no infinity. A number that is not finite is written as the string `"NaN"`, `"Infinity"` or `"-Infinity"`, where `JSON.stringify` would write `null`; the xychart and quadrant chart models do so.

## Title precedence

Where the title comes from differs by type, because the types set it through different DB setters. Each type's page states its own rule; the cases are pinned in `crates/ferrigura-syntax/tests/title_precedence.rs`.

- **Pie and the other Langium types**: `Diagram.fromText` sets the front matter's title first, then `populateCommonDb` sets the grammar's title, but only when that is non-empty. So the grammar's title wins when it is non-empty, otherwise the front matter's title is used, otherwise the title is `""`. The grammar's own rule is that the last `title` line wins, even when it is empty; an empty last title therefore lets the front matter title through.
- **Gantt and sequence**: their grammars set the title on the DB directly, so the last `title` statement of the body replaces the front matter title even when it is blank.

## Front matter

Only the front matter `title` is read. The `config` block and every other key belong to the configuration ([0008](./decisions/0008-canonical-model-and-typed-views.md)) and are not in any model. The front matter itself is removed before lexing. The number of lines it occupied is kept only to report error positions against the original input. The parsers also map the position of an error back over the directives and the comment lines that they leave out.

## Pie

- `sections` are in the order of first appearance. A label given again keeps its first value and position, as `addSection` does.
- A negative value is an error, and it is checked before the duplicate test, so a negative value under a repeated label is still an error, as in the reference.
- `showData` is true only when the keyword directly follows `pie`.

## Flowchart

The flowchart model is the DB state after parsing (`flowDb.ts`), with the names of the DB in camelCase. The full field list and the exclusions are in [its page](./diagrams/flowchart.md); the rules here are the ones the other diagrams do not share.

- **Header texts use the flowchart's own rules.** `accTitle` is the grammar's trimmed value without leading blanks. A block or single-line `accDescr` is the grammar's trimmed value with each line break and the blanks after it reduced to one line break. Blank lines are not collapsed, which differs from the pie and info converter in section 5 above.
- **Title.** The flowchart grammar has no `title` statement, so `title` is the front matter title, or `""`.
- **Labels.** Each label carries its kind as `labelType`: `text`, `string` (double-quoted) or `markdown` (quoted, between backticks). The text is raw; Markdown is parsed at render time with Ferromark.
- **Undefined is `null`.** A DB field the input never sets is `null` (`shape`, `link`, `linkTarget`, `style`, `interpolate`, `animate`, `animation`, `dir`, `length` of an `INVALID` link, the shape data fields). An empty list is `[]`.
- **Order.** Vertices are in creation order, edges in creation order (the order of the DB's `edges` array), subgraphs in closing order (a nested subgraph closes first), with a repeated id merged into its first position. Subgraph `nodes` keep the grammar's order, in which a chain's later nodes come first (`A --> B --> C` gives `[C, B, A]`).
- **Edge ids.** The `id` is always present: the user's `e1@` id, or the generated `L_<start>_<end>_<n>`, where `n` counts the edges already drawn between the same pair. Tooltips are kept by id even when no vertex has that id.
- **Config is not in the model.** `maxEdges` (default 500) and `securityLevel` (default `strict`, used by `formatUrl` when storing `click` links) are parser options. `htmlLabels`, `inheritDir` and `curve` act at render time and are not in the model.

## Embedded diagrams

A flowchart and a state diagram list the blocks that embed a diagram ([0029](./decisions/0029-embedded-diagrams.md)) as `blocks`, in source order. The key is left out when there are none. An entry has:

- `id`, the id of the block and of the node that draws it, which the model holds like any other node: a vertex of a flowchart, a state;
- `title`, sanitized as a node label, `""` when the block has none, and its `labelType`;
- `text`, the text between the opening line and the closing `}`, without the indentation that its lines have in common. It is not parsed: comments, directives and front matter are part of it;
- `folded`, whether shape data with `view: collapsed` names the block.

The line of the block and the indentation it lost serve the error positions and are not in the JSON.

## XyChart

The xychart model is the DB state after the parse, before the chart builder runs, with the field list in [its page](./diagrams/xychart.md). Its own rules:

- **Orientation** is the header keyword when it is given, else the configuration's `chartOrientation`. The keyword is compared as typed, so `HORIZONTAL` is `vertical`.
- **Title** is the DB's `getDiagramTitle()`, so a grammar title replaces the front matter title even when it is blank. The DB's `getXYChartData().title` is not used: only `getDrawableElem` sets it.
- **Absent values are `null`.** A category without a value is `[category, null]`. The other fields keep `""` and `[]` as the rule above says.
- **Non-finite numbers** (the range of a chart with no plot, or a number beyond the double range) are the sentinel strings, as in the other models.
- **X values are strings** as the DB stores them: the category, or the JavaScript string of the linear position (`1.6666666666666667`, `1e-7`).
- **Colors** are the palette entries of the theme the configuration resolves to, one per plot in declaration order. A theme that ferrigura does not ship resolves by ferrigura's rule ([xychart](./diagrams/xychart.md#differences-from-mermaid)).

## QuadrantChart

The quadrant model is the DB state after the parse, before the chart builder lays it out, with the field list in [its page](./diagrams/quadrant.md). Its own rules:

- **Coordinates** are `Number(text)` of the token the grammar read, the value the scale reads: `0x5` is 5, and `0,5` is `"NaN"`.
- **Entities** keep the placeholders the DB holds (`ﬂ°°35¶ß`); the renderer decodes them.
- **Styles are present only when set**: a point or class without a `radius` has no `radius` key.
- **Order**: the points are in the DB's order, the last source line first, and the classes are a list of `[name, styles]` pairs in the order of their first definition.

## ER

The ER model is the DB state after parsing (`erDb.ts`), with the DB's names in camelCase, as the flowchart's model is. The full field list and the exclusions are in [its page](./diagrams/er.md); the rules here are the ones the other diagrams do not share.

- **Sanitized texts.** The header texts (`accTitle`, `accDescr`), the subgraph titles and the front-matter title are the DB's values after DOMPurify ([`sanitize.rs`](../crates/ferrigura-syntax/src/sanitize.rs)), with the DB's whitespace rules applied after it. Entity names, aliases, attributes, roles, styles and class names are raw.
- **Ids.** An entity id is `entity-<name>-<n>`, where `n` is the number of entities before it. A relationship end is an entity id, or the id of a subgraph of that id when one exists at the point of the statement.
- **Members.** A subgraph's `nodes` are the values the grammar gives inside it, in order: entity names, nested subgraph ids, and the strings of the `classDef`, `class`, `style`, `accTitle` and `accDescr` statements. Empty and repeated strings are dropped. These are the DB's members, not what the renderer draws.
- **Cardinalities** are the DB's strings (`ZERO_OR_ONE`, `ONLY_ONE`, `MD_PARENT`, and the rest); `cardA` is the end on the right of the line, `cardB` the end on the left.
- **Classes.** An entity's `classes` are the names given by `:::` and `class`, without the `default` that the DB starts with. A class keeps its `textStyles`, which the DB derives from its styles.

## Gantt

The gantt model is the DB state after `getTasks()` (`ganttDb.js`), with the field list and the exclusions in [its page](./diagrams/gantt.md). Its own rules:

- **Dates are numbers.** `startTime`, `endTime` and `renderEndTime` are epoch milliseconds in UTC, and `null` is a date the DB leaves unresolved or an Invalid Date. The parser takes the current time as an option (`now`), for the dates that take missing parts from the clock; the tests pass a fixed clock and read dates in UTC.
- **Sanitized texts.** `title`, `accTitle` and `accDescr` are the DB values after the sanitizer of the flowchart ([`sanitize.rs`](../crates/ferrigura-syntax/src/sanitize.rs)), with the DB's whitespace rules. A `title` statement overrides the front matter title even when it sanitizes to empty. Task texts and section names are raw.
- **Links** map a task id to the URL of its `click … href` statement (after `sanitizeUrl`, or as written when `securityLevel` is `loose`), for the tasks that exist when the line is read. Callbacks are not in the model (decision 0006).
- **Statements are raw.** `dateFormat`, `axisFormat`, `tickInterval` and `todayMarker` keep the text after their keyword, blanks included; `includes` and `excludes` are lower case and de-duplicated in first-seen order.

## Sequence

The sequence model is the DB state after parsing (`sequenceDb.ts`), with the field list and the exclusions in [its page](./diagrams/sequence.md). Its own rule:

- **Links keep the key order of a JavaScript object.** An actor's links keep JavaScript `for…in` order: the array indices (the canonical integers from 0 to 2^32 − 2) first, ascending, then the other keys in insertion order; a repeated key keeps its place and takes the new value. The model holds them in a `JsObject` ([`js_object.rs`](../crates/ferrigura-model/src/js_object.rs)), which serde writes as a JSON object in that order. `properties` stay an object, as no output depends on their order.

## Mindmap

The mindmap model is the DB state after the parse (`mindmapDb.ts`): the tree from the first node, with the fields and the exclusions in [its page](./diagrams/mindmap.md). Its own rules:

- **Texts are the DB's values.** `nodeId`, `descr`, `icon` and `class` are the sanitized texts of the DB ([`sanitize.rs`](../crates/ferrigura-syntax/src/sanitize.rs)), and the entity placeholders stay as the DB keeps them (`ﬂ°°35¶ß`), which the renderer decodes.
- **Configuration values keep their type.** `width` and `padding` are the configuration's values as the reference holds them: a number, unless the text gave another type (a string or a boolean), and the doubling of the rounded, rectangle and hexagon shapes turns the value into a number. An array or an object does not replace the default number.
- **Empty and absent are `""`.** `icon` and `class` are `""` when the DB has none, and `root` is `null` when the text has no node.
- **The renderer's data is left out.** `getData`, the sections, the layout and the shape names are the renderer stage.

## Json

The JSON model is the document with what the statements say about its values, with the fields in [its page](./diagrams/json.md#model). Its own rules:

- **A value keeps what the source wrote.** A number is the text of its token, so `1.50` and `1e400` stay as they are. An object is a list of `{ key, value }` in source order, and a key that is repeated is there each time.
- **Strings are the values of their JSON escapes.** `\u0041` is `A`, and half of a surrogate pair is the replacement character U+FFFD.
- **Paths are resolved.** The classes, styles and views that statements give to a path are on the value it names, and the keys `classes`, `styles` and `view` are there only when a statement names the value.
- **Class names that no `classDef` defines** stay in the `classes` of a value.
- **A YAML diagram has the same model**, with the kinds of content that only YAML has: `literal` for the text of a `|` block, and `alias` ([its page](./diagrams/yaml.md#model)). A key is the text that the source has for it, and a text has its folding and its escapes resolved.

## Left out, and why

- **Escaped text.** Escaping for SVG belongs to rendering. Sanitizing is in the model for the flowchart DB only (see Sanitization above).
- **Configuration and directives.** `%%{init: …}%%` and the front matter `config` block are read by `ferrigura-syntax`'s `config` module and resolved by `ferrigura-model`'s `config` module (the effective configuration). The grammar treats directives and comments as hidden, so they never reach a model.
- **Source positions.** Errors carry them; models do not.
