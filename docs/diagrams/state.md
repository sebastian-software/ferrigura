# State diagram

A state diagram draws states, the transitions between them, composite states with concurrent regions, forks, joins, choices and notes. It starts with `stateDiagram` or `stateDiagram-v2`; both headers are one diagram type with one configuration section, `state`. ferrigura parses it with a hand-written scanner and recursive-descent parser in `ferrigura-syntax` (`src/state/`), draws it with the unified renderer in `ferrigura-render` (`src/state/`, with the state shapes and cluster kinds under `src/unified/`) and lays it out with ELK Layered. The shared machinery is in [flowchart.md](./flowchart.md); this page covers what is specific to states.

Every label is read as Markdown, as `state.markdownAlwaysOn` is on by default, and as Mermaid 13 reads it ([0028](../decisions/0028-label-text-as-mermaid-13-reads-it.md), [flowchart labels](./flowchart.md#labels)): emphasis, code spans and list items, `<b>`, `<i>`, `<u>`, `<s>`, `<sub>` and `<sup>`, and a line break at `<br>` and a written `\n`; any other tag is drawn as written.

## Default look

Ferrigura draws a state diagram in its own look ([0023](../decisions/0023-the-default-rendering.md), [flowchart](./flowchart.md#default-look)). A state diagram is laid out by the flowchart's pipeline and engine, so the measures carry over unchanged: a node grows to give the edges of its busiest side room, the edges of a side meet it as a bundle around its middle, spacings are wider, ferrigura's own node placement puts chains on one line, and an edge label sits in a gap of its edge. Edges, outlines, shadows and arrowheads are the flowchart's. The parts that only a state diagram has are drawn so:

| Element              | Default                                                                                                                                                                                                                                                                                                                                                                         |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State                | The flowchart's rectangle: 1.25 px outline in `stateBorder`, corner radius 8, the soft shadow; the label is centered, with 16 to the outline at the sides where it fills the state's least width of 136; a wider state rounds up to the next step of 24, and the states of a chain or a rank share their size, as the [flowchart's boxes](./flowchart.md#default-look) do       |
| State with a body    | The outline and corner radius of a state; the title centered above the divider, the rows at the left; 16 at the sides, 10 above, between and below the parts, at least a plain state's width                                                                                                                                                                                    |
| Start state          | Role `terminal`: the accent color                                                                                                                                                                                                                                                                                                                                               |
| End state            | Role `terminal`: an accent ring around an accent dot; each transition into an end state meets an end state of its own, which stands beside it                                                                                                                                                                                                                                   |
| Choice               | Role `decision`: the warm tint and outline; it keeps its size of 28 and does not grow with its edges; a branch to a state beside it leaves from its side tip                                                                                                                                                                                                                    |
| Fork, join           | Role `junction`: filled with the line color                                                                                                                                                                                                                                                                                                                                     |
| Composite state      | Tinted rounded frame with the title inset by 24 in the top border, like a flowchart group; `groupTitlePosition` (`state.` or top level) takes only the top positions and `auto`                                                                                                                                                                                                 |
| Concurrency region   | A dashed frame (4 on, 4 off) without a fill, corner radius 8, padded by 24 on every side; the regions of a composite stand in one row                                                                                                                                                                                                                                           |
| Note                 | Rounded `noteBkgColor` fill with a 3 px inset rule in `noteBorderColor` and no shadow beside its state                                                                                                                                                                                                                                                                          |
| Transition label     | `transitionLabelColor`, muted, in a gap of its edge                                                                                                                                                                                                                                                                                                                             |
| Long word            | A word in a state's label or a transition label is never broken inside: a line that holds a word wider than the wrapping width stays one line, and the state grows as wide as the word needs, with its usual padding. The label still wraps between words. A word wider than 4 times the wrapping width (`WHOLE_WORD_LIMIT`, a pasted URL) is broken as the reference breaks it |
| Transition to itself | The flowchart's self-loop, on the side without a note                                                                                                                                                                                                                                                                                                                           |

A composite state's `classDef` sets the fill and stroke on its outer frame. Its `color` sets the title text. The inner rectangle stays transparent so the title remains visible.

The default lays values for the state's own tokens under the user's `themeVariables`, in the light and the dark set: `stateBorder`, `stateLabelColor`, `transitionLabelColor`, `labelBackgroundColor`, `compositeBackground`, `compositeTitleBackground`, `altBackground`, `noteBkgColor`, `noteBorderColor` and `noteTextColor`; `transitionColor` and `stateBkg` follow `lineColor` and `mainBkg` as the theme derives them. The state rules keep reading these tokens, so a user's value for any of them wins, and a `classDef` keeps the last word over the roles. Both sets are held to the contrast ratios of the flowchart's.

Set `themeVariables.accentColor` to an opaque hex color to change the start dot and the end state's ring and dot. Each tone uses the [shared accent contrast check and fallback](../decisions/0023-the-default-rendering.md#decision).

The regions of a composite stand side by side across their flow, in one row however many there are: stacked along the flow, they would read as one after the other. Where the states of every region run from left to right or back, the regions stand in one column.

Two transitions between the same two states that both carry a label, such as `Draft --> Review : submit` and `Review --> Draft : request changes`, run as two straight parallel lines on both sides of the line through the states' middles, each label in a gap of its own line, when they are the only transitions of the sides of the states that face each other: both states are made wide enough before the layout for the labels to stand side by side, 24 apart, with 12 left at the ends of the sides, and they stay in the middle of their region. From top to bottom, where a label would stand past the sides of the states, they take one class more where that holds it, or else the label wraps onto at most two lines so that it stands within them. Where one of the two carries a label, the other runs on the line and the labeled one beside it. A single labeled transition back runs straight beside the axis also where other transitions of its sides stand on the far side of it, as a transition that skips ahead from the same state does. Other twins beside other transitions of their sides, and twins at a state that cannot grow, such as a choice, keep a bundle in the middle of the sides and turn out alike ([0023](../decisions/0023-the-default-rendering.md)).

Alike transitions into one state run together into one arrowhead, and alike transitions out of one state leave as one line, as the [merged edges](./flowchart.md#merged-edges) of a flowchart do. The bar of a fork or a join keeps a line for each of its transitions, and the branches of a choice run together only where all of them are alike.

A choice's branch to a state that stands beside it leaves from the side tip of the choice and turns once, as the branch of a flowchart's decision does, also where the other branches run together.

A note stands beside its state, at the state's height, so that the states of the main flow stay on their axis: `right of` to the right and `left of` to the left in a layout from top to bottom, `right of` below and `left of` above in a layout from left to right, where the transitions meet the left and the right side ([0023](../decisions/0023-the-default-rendering.md)). The note stands 32 from its state's side, centered on it, joined by a straight dashed connector. The notes take no part in ELK's layout: their state keeps the note's room on the note's side only, as a label of the state at the note's place that ELK holds in the state's margins, and after the layout its notes go into that room (`state/notes.rs`). The side without a note keeps no room, unless the state has a transition to itself: the loop stands there (`unified/loops.rs`). The note's group belongs to the state's parent, so a composite state's frame holds the notes of its states. A note on a composite stands beside its frame, whose size a first layout gives, and two or more notes on one side stand in a column along it, 8 apart, each with its own straight connector. A state keeps its notes where the reference puts them, a group of their own laid out from top to bottom below the state, when it has an invisible transition to itself, when a note of a column would stand beside it over less than 8, or when a note would touch anything it does not belong to.

## Embedded diagrams

A state diagram takes the `mermaid <id>["Title"] { … }` blocks of a [flowchart](./flowchart.md#embedded-diagrams), at the start of a line, in the root and in composite states. The block is a state: transitions, notes, `class`, `style` and `click` name it by its id, which therefore holds no `-`. It cannot be the id of a `[*]` state, such as `root_start`, `root_end` or `Shop_start` in the composite state `Shop`, when the diagram has that state. The frame, the panel and the folded box are the flowchart's.

- `<id>@{ view: collapsed }` on a line of its own folds the block, before or after it. Shape data does nothing else in a state diagram: another key, or an id that no block has, is an error.
- A `"` that starts a string needs its closing `"`. Mermaid reads one without it as a part of an id; before a block it is an error, as the block could stand in the string.
- The id cannot be that of another block, of a state with a description, a body or a kind (`<<choice>>`), or `root`, the name of the diagram's own document.

## Model

`ferrigura_model::state::StateDiagram` is the Diagram DB after parsing (`stateDb.ts`), read before `getData()` runs, because `getData()` translates the document once more.

- **Header:** `title` (the front matter's, sanitized), `accTitle`, `accDescr`.
- **`direction`** is the DB's `getDirection()`: the first `dir` statement of the root document, `TB` when there is none. **`layoutDirection`** is the direction the layout uses (`getData().direction`): the last `dir` statement of the root document. They differ when a diagram gives several.
- **`document`** is the root statement tree after `docTranslator`. A statement carries only the keys its JavaScript object has, tagged by `stmt`: `state` (`id`, `type`, `description`, `classes`, `doc`, `note`, `start`), `relation` (`state1`, `state2`, `description`), `dir`, `classDef`, `style`, `applyClass` and `click`. A statement the DB ignores but the document keeps (`scale`, `hide empty description`, an accessibility text, a composite's bare name, a floating note) is a JSON string, because it counts in the test for a trailing region.
- **`states`**, the root document's states in the order of their first mention: `id`, `type` (the first type the state was given), `descriptions`, `doc`, `note`, `classes`, `styles` and `textStyles` (always empty here).
- **`blocks`**, the [embedded diagrams](../canonical-model.md#embedded-diagrams), left out when there are none.
- **`relations`**, **`classes`** (`id`, `styles`, `textStyles`) and **`links`** (one per `click` statement, in source order).

The model leaves out `dividerCnt`, `startEndCount`, the link map's keys beyond the state id, the callback functions and tooltips' bindings, `getData()` and the DB's `stmt` field on entries. A trailing concurrency region gets a random id in the reference; the model writes `<generated:k>` for the k-th one, in the order the reference creates them. The conventions common to all models are in [canonical-model.md](../canonical-model.md).

## Parsing

The text goes through the shared preparation (front matter, directives), comment-line removal and `encodeEntities`, and gets one line break at the end, as `Diagram.fromText` does. There is no closing-brace rewrite. `parse_grammar` runs the grammar and the DB alone, as the ported specs call the reference's parser.

**Scanner** (`state/scanner.rs`). The rules of `stateDiagram.jison` in file order on a state stack ([0007](../decisions/0007-hand-written-parsers.md)): first match wins; a rule with no condition applies in INITIAL only; the whole grammar is case-insensitive (`%options case-insensitive`); keyword literals ending in a word character get the implicit word boundary, while literals followed by `\s+` or `\s*` (`classDef`, `stateDiagram`, `as`) have none. Zero-length matches are tokens (class definition ids, style lists, accessibility values, state ids, note text), and the scanner makes Jison's last attempt at the end of the input. The table lists every rule with its line in the grammar.

**Grammar** (`state/grammar.rs`). Recursive descent over the tokens. A document is a list of statements with no separator needed, so `A B` is two states; inside `{ … }` newlines are not tokens. Lookahead tells `idStatement`, `idStatement DESCR` and `idStatement --> idStatement [DESCR]` apart (a relation keeps its description, a state keeps none), a composite with or without a body, and the `state "text" as ID` forms.

**DB** (`state/db.rs`). `docTranslator` turns `[*]` into `<parent>_start` or `<parent>_end` (the root parent is `root`), splits a document at its dividers into regions, and gives each trailing region a generated id; `extract` then fills the root-level maps. The one parse-time error that `extract` can raise is kept: a composite with two or more descriptions fails with the reference's "Group nodes can only have label" error, which the port finds by simulating `dataFetcher`'s accumulation of descriptions.

Quirks of the reference that are kept on purpose:

- A state keeps the first `type` it was given: `A --> B` and then `state A <<fork>>` leaves `A` a plain state.
- `class`, `:::` and `style` on a state, and relations, inside a composite do not reach the DB maps (only root statements are extracted). The drawing still shows the relations, from the composite's `doc`.
- `classDef default …` is a parse error (the lexer gives `DEFAULT_CLASSDEF_ID`, the grammar expects `DEFAULT`). A standalone `A:::cls` outside a relation adds no class.
- `state foo` and `state foo : d` alone create nothing. `title Foo` in the body creates the states `title` and `Foo`; only the front matter sets a title. `note "text" as N` (a floating note) is the string `note `.
- A line that holds `direction TB` (or `BT`, `RL`, `LR`) from the current position is one `direction` token, so a description such as `A : foo direction TB` loses its state.
- `;` is not a separator. It belongs to an id and ends a description or note text.
- `A - B`, `A -> B` and `--> A` are parse errors. `A --> B : ` has no label; `A --> B : x:y` keeps its colon.
- Whitespace before a line break swallows it, so `click A "x" "y"  ` followed by a line is an error.
- A block note keeps the indentation of its later lines; `note right of A  : text` (two blanks before the colon) keeps the colon in the text.
- `state "x" as S1:alt` has the descriptions `["x", "alt"]` and the id `S1`; with a body the description and id are kept raw. `[*] : desc` gives the start state a description.
- A composite whose last region is empty (a `--` right before `}`) loses its dividers and is drawn without regions, as in Mermaid 13 (D115). Mermaid 12 kept each `--` as a leaf divider and could not draw it (`No such shape: divider`). Mermaid 13 also warns (`EMPTY_REGION`); ferrigura does not.
- A composite id with a trailing blank (`state "x" as [*] {`) is keyed `[*]` in the DB and drawn as `<parent>_start`, because the second `docTranslator` pass trims it.
- `classDef … color:x` also puts `fill:x` into `textStyles`, which only the DB holds. `style A …` twice replaces the first; `class A,B foo` gives both `foo`.
- A `style` or `classDef` statement is split at every comma, and, as in Mermaid 13, a piece without `:` is joined back onto the one before it when that one has an open parenthesis or is a `font-family` list, so `fill:rgb(255, 200, 200)` stays one declaration.
- `click A "url" "tip"` keeps the quotes of both values; the renderer strips them.

## Layout and rendering

`state/mod.rs` is `stateRenderer-v3-unified.ts`: it builds the layout data with `state/data.rs`, sets the diagram type `stateDiagram` for both headers (it names the markers), runs the unified pipeline, wraps clickable states, and writes the title and the root. The root is `<svg class="statediagram" aria-roledescription="stateDiagram">`, the title is `statediagramTitleText`, and the viewBox is padded by 8.

**Layout data** (`state/data.rs`, `dataFetcher.ts` and `stateDb.getData`). Each state becomes a node: `rect` with a corner radius of 10 and padding 8 (`rectWithTitle` when it has two or more descriptions, the first being the label), `stateStart` and `stateEnd` for `[*]`, `fork`/`join`, `choice`, and for a composite `roundedWithTitle` as a group (a concurrency region is a `divider` group). Every node gets `wrappingWidth` and `minWidth` from `state.wrappingWidth` and `state.minNodeWidth` (120). A note adds a `<id>----note-<n>` node inside a `<id>----parent` group of shape `noteGroup` (padding 16) and a dashed `note-edge`. Relations become `edge<n>` edges with the barb marker of the look. `graphItemCount` is shared by DOM ids and edge ids: it grows for each relation and each note group, not for each node, and a node's DOM id `state-<id>-<n>` takes the counter at its last visit. Containers take color slots in pre-order; a divider region inherits its parent's slot. The classes are `<classes> statediagram-state`, and groups add `statediagram-cluster` (and `-alt` on alternate depths).

**Shapes and clusters.** `unified/shapes/rect_with_title.rs` (a title above a divider, then the rows; the rows are measured by their first line), `unified/shapes/state.rs` (`forkJoin`, `stateStart`, `stateEnd`), `unified/shapes/symbols.rs` (`choice`) and, for the clusters, `unified/clusters.rs` (`roundedWithTitle`, `noteGroup` and `divider`, which paint no title).

**Markers.** The barb (`unified/markers.rs`): `barb` in the classic look and `barbNeo` with its margin variant in the neo look; ids are `<svgId>_stateDiagram-barbEnd[-margin]`. The edge offset of `arrow_barb_neo` is 5.5.

**Style sheet** (`state/style.rs`, `styles.js` and the shared rules). Colors are custom properties on the diagram id ([0011](../decisions/0011-themes-as-css-variables.md)); the palette rules of `genColor` come first, for the two color themes. The selectors that match nothing in the reference (`g.stateGroup`) are not written, and neither are the reference's `//` comments, which are not CSS; the nested `text {}` inside `.state-note` is written flat as `.state-note text`, as stylis writes it. The sheet has no rule for a node's paths, so the rough outlines of a note, a choice and an end state carry their colors as presentation attributes, as the reference's shapes write them: the note's `noteBkgColor` and `noteBorderColor`, the choice's `mainBkg` and `nodeBorder`, and the end state's `mainBkg` ring stroked with `lineColor` around a `stateBorder` dot.

**Links.** After the render, a clicked state's node is wrapped as `<a xlink:href title>` around its `<g>`, with no transform on the anchor and the surrounding quotes stripped; unless `securityLevel` is `loose`, disallowed schemes are replaced with `about:blank` while accepted URLs are kept verbatim; only leaves are wrapped.

## Differences from Mermaid

- **Labels are SVG text**, also with `htmlLabels: true` ([0009](../decisions/0009-svg-text-labels.md)).
- **`layout: dagre`** is laid out with ELK ([0012](../decisions/0012-layout-engines-ported-exactly.md)); `look: handDrawn` in the site configuration takes the classic geometry.
- **One `extract`.** The reference runs `extract` at the parse and again when it draws, and `docTranslator` twice during the parse; the second runs give the same states, relations, classes and links, so the port runs it once. The exception is the trimmed-id case above, which the parse reproduces.
- **Clicked state links.** Unless `securityLevel` is `loose`, disallowed URL schemes are replaced with `about:blank` at render time while accepted URLs stay verbatim.
- **A note before its state.** A state that a note names first (`note right of A : hello`, then `A --> B`) is a plain state. Mermaid leaves its shape undefined and fails with `No such shape: undefined`.
- **Merged edges.** In the default look, alike transitions run together unless `elk.mergeEdges` is `false` ([merged edges](./flowchart.md#merged-edges)). Mermaid leaves `mergeEdges` off and, when it is on, merges every edge that ELK can.
- **Callbacks** are not kept ([0006](../decisions/0006-rust-only-no-browser.md)).
- **Curves.** `state.curve` and the top-level `curve` are accepted and draw nothing differently: ELK routes every transition, and the default rendering draws it rounded or straight ([0023](../decisions/0023-the-default-rendering.md)).

## Known gaps

Transitions are masked under their edge labels so labels read cleanly on any ground without an opaque background rectangle.

## Checking it

ELK sets a transition's curve to `linear` or `rounded` during routing, so no curve key reaches
it. The [curve probe](../../tools/port/geometry/probes/state/p01-flowchart-curve.mmd)
compares branching and returning transitions with `flowchart.curve: stepAfter` in Chromium.

- The fixtures of both folders (`e2e/diagrams/state-diagram/`, `e2e/diagrams/state-diagram-v2/`) and the probes under `tools/port/geometry/probes/state/` are pinned in the snapshots (`crates/ferrigura/tests/snapshots/svg.tsv`), and the visual regression suite renders the state cases of `tools/port/visual/corpus.txt` in Chromium.
- Rust: the `state_*_spec.rs` files in `ferrigura-syntax/tests` (ported from the reference's state specs; the renderer and DB-direct tests are ignored with their reasons), `state_data_*_spec.rs` in `ferrigura-render/tests` (color slots, notes, styles), `crates/ferrigura/tests/state.rs` for the root, markers, title and the colors of the rough shapes, and the state graphs among the captured inputs of `ferrigura-elk` (`tests/corpus/state-diagram*`).

## Learnings

- **The DB and the layout disagree about the direction.** `getDirection()` returns the first root `dir`, `getData().direction` the last; the layout uses the second. A `dir` inside a composite is that composite's own direction.
- **Only the root document is extracted.** Anything the DB maps hold for a state in a composite, such as classes, styles or relations, is missing; `dataFetcher` reads classes and styles from those maps, so a class on an inner state is not drawn.
- **`graphItemCount` is visible in the SVG.** The ids `state-<id>-<n>` and `edge<n>` depend on the order in which the fetcher visits states and on which visits bump the counter, so the walk must follow the reference's `setupDoc` order exactly.
- **State labels start at the label's origin.** The state stylesheet has no `.node .label text { text-anchor: middle }`, which is the flowchart's rule. The label group sits at `translate(-W/2, -H/2)`, with W the label box widened to `state.minNodeWidth`, and `rectWithTitle` titles and cluster titles start at their origin too. The unified renderer takes the anchor from the diagram type (`pipeline::node_anchor`).
- **The note's size** is the larger of its label box plus twice the padding and the node's width, which comes from the measure step's minimum of 120. The note padding is `flowchart.padding` (15 by default), not a state key.
- **rough.js at roughness 0.** The solid fill of a polygon is an open path (`M p0 L p1 … L pn`), while the choice's `rc.path` with `Z` is closed. Every stroke side is drawn twice; the passes lie on the side, so length and sampling match, and only the random divergence point of each stroke moves control points. Fork bars, notes and choices use `shapes/rough.rs` for this.
- **Spacing keys do nothing with ELK.** The reference sets `nodeSpacing` and `rankSpacing` on the layout data (50 each), but only layouts other than ELK read them; ELK reads its own options, so the renderer reads neither.
- **Both headers are one type.** The detector id is `stateDiagram`, so `stateDiagram-v2` shares the section, the marker ids and the root class; the header is case-sensitive in the detector and case-insensitive in the lexer.
- **A note's group has no parent.** `dataFetcher` gives the `<id>----parent` group no `parentId`, so the reference lays out the note of a state inside a composite outside the composite's frame. The default puts the group into the state's parent when the note stands beside its state.
- **A note's group cannot turn.** Laid out from left to right, the group would set the note beside its state, but the transitions that cross the group's frame keep it a layer of its own; the default takes the notes out of ELK's layout instead.
- **Directive text stops at U+2028, U+2029 and a bare CR** in the reference's regex (`loose_directive_len` in `preprocess.rs`); a fuzzer found this through state inputs, and it applies to every type.
