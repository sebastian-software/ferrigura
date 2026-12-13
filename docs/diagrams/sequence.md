# Sequence diagram

A sequence diagram draws participants as columns and the messages between them as arrows from top to bottom, with notes, `loop`, `alt`, `opt`, `par`, `critical`, `break` and `rect` blocks, activations, boxes around participants, and sequence numbers. It starts with the keyword `sequenceDiagram`. ferrigura parses it with a hand-written parser that ports the Jison grammar `sequenceDiagram.jison` and the DB `sequenceDb.ts` (`crates/ferrigura-syntax/src/sequence/`), and draws it with a renderer of its own (`crates/ferrigura-render/src/sequence/`). There is no layout engine: one pass over the messages places everything, as `sequenceRenderer.ts` does.

## Default look

By default, ferrigura draws a sequence diagram in its own look ([0023](../decisions/0023-the-default-rendering.md)); `compat` draws the reference's ([flowchart](./flowchart.md#default-look)). Both are drawn by the port of the reference's renderer; the default draws the neo geometry whatever `look` says, with participant boxes that fit their names, and changes the paint and the measures (`crates/ferrigura-render/src/sequence/design.rs`).

| Element                 | Default                                                                                                                                             |
| ----------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| Participant             | `actorBkg` box with a 1.25 px `actorBorder` outline, corner radius 8, the soft shadow; the name at weight 600 unless `actorFontWeight` sets another |
| Actor                   | Role `actor`: the figure's lines in the accent of the flowchart's `terminal`, 1.5 px                                                                |
| Database                | Role `data`: the cylinder in the `data` tint and outline, as the flowchart's cylinder                                                               |
| Other glyphs            | Neutral: `actorBorder` lines on `actorBkg`                                                                                                          |
| Lifeline                | 1 px in `actorLineColor`                                                                                                                            |
| Message                 | 1.5 px in `signalColor`, dashed for a dotted arrow; the default's slim, notched arrowhead with its tip where the reference's is                     |
| Message text            | `signalTextColor`; a lifeline behind it stops at its box                                                                                            |
| Frame                   | One rounded outline (radius 8, 1.25 px, `labelBoxBorderColor`); sections divided by a dashed hairline; the keyword in a tag in the corner           |
| `alt`, `opt`            | Role `decision`: the outline, the tag and its keyword in the decision's colors                                                                      |
| Activation              | `activationBkgColor` bar with a 1.25 px `activationBorderColor` outline, corner radius 2                                                            |
| Note                    | Flat paper: `noteBkgColor`, a 1 px `noteBorderColor` outline, square corners, no shadow                                                             |
| Box around participants | The user's color as a tint at 16 % opacity, a hairline outline, corner radius 12                                                                    |
| `rect` background       | The user's color, corner radius 8, no shadow                                                                                                        |

### Layout

The default keeps the renderer's single pass and changes what it is given, so that the columns and rows keep an even, calm rhythm and widen only where a label needs room. The reference sets every column at least 150 wide with 50 between, so short names stand far apart, and its row of participants is as high as a glyph's band even where no participant has a glyph.

- **A participant's box fits its name**: 16 at the sides, 12 above and below, at least 96 wide. A queue's column is 24 wider for the end of its cylinder; a wrapped name keeps the 150 of the configuration's `width`.
- **The row of participants is as high as its tallest participant needs**: a box, or a glyph's band (the glyph's 44, 6, the name and 6) where an actor, a boundary, a control, an entity, a database, a queue or a collections stands in it. The boxes stand on the row's bottom, where the lifelines start; at the bottom of the diagram they hang from the lifelines' end.
- **The columns share one pitch**: the widest participant's box and 40, at least 150 between two lifelines. Two neighbors stand farther apart only where a message or a note between them needs it: the label's width, 10 at each side, and 40, so that 30 are left to each lifeline. The 40 is the configuration's `actorMargin` by default; a configured value other than the reference's 50 stays.
- **The rows keep the reference's rhythm**, which is already even: a message of one line takes a row of 50, each line more its line height; a note its text and 10 around it, 10 below the row before; a frame opens 10 below the row before with a row of 35 for its tag and title, a section 15 below its last message with a row of 30, and a frame closes 10 below its last message, so that nested frames step in by 10.
- **A frame's title stands beside its tag**: the tag is the keyword with 10 at each side, 26 high, in the frame's corner; the title starts 10 after it, its middle on the tag's middle, without the reference's brackets, and a section's title starts below its divider at the same column. The reference centers the titles over the frame, where the lifelines cross them.
- **A label interrupts the lifelines behind it.** The lifelines are masked in the box of every message's text and frame title, 4 around the text with a corner radius of 4, so the label needs no background and reads on a box's tint or a `rect`'s color.
- **Activations keep the reference's measures**: 10 wide, a nested one 5 to the right of the one it is in, from the message that opens it to the one that closes it.

The default lays values for the sequence's own tokens under the user's `themeVariables`, in the light and the dark set: `actorBkg`, `actorBorder`, `actorTextColor`, `actorLineColor`, `signalColor`, `signalTextColor`, `labelBoxBkgColor`, `labelBoxBorderColor`, `labelTextColor`, `loopTextColor`, `activationBkgColor`, `activationBorderColor` and `sequenceNumberColor`; `noteBkgColor`, `noteBorderColor` and `noteTextColor` are the state diagram's. A user's value for any of them wins. The palette themes' colors per participant are not used. Both sets are held to the contrast ratios of the other types.

Set `themeVariables.accentColor` to an opaque hex color to change the lines of an actor figure. Each tone uses the [shared accent contrast check and fallback](../decisions/0023-the-default-rendering.md#decision).

## Model

`SequenceDiagram` (`crates/ferrigura-model/src/sequence.rs`), version 2, is the DB's state after parsing. Field names are the DB's, in camelCase; a field the DB leaves `undefined` is `null`.

- `title`, `accTitle`, `accDescr`: the DB's values after the sanitizer, with the DB's whitespace rules. A body `title` replaces the front matter title even when it is blank.
- `actors`: in the DB's order, each with `id`; `name`, the id as written (an alias sets only the description); `description`, the alias or the text after `as`, else the name; `type`, `participant`, `actor` or the `type` of the `@{ … }` metadata as YAML gives it (a number stays a number); `wrap`; `box`, the index into `boxes` or `null`; `prevActor` and `nextActor`; `links`, in the key order of a JavaScript object; and `properties`.
- `boxes`: `name` (`null` without a title), `wrap`, `fill` (the color as written, or `transparent`) and `actorKeys`, the ids in the box with repeats kept.
- `messages`: every item in the order `apply` stores it, each with `id`, `from`, `to`, `message`, `wrap`, `type`, `activate`, `centralConnection` and `placement`. `type` is the name of the DB's `LINETYPE` (`SOLID`, `DOTTED_OPEN`, `LOOP_START`, `NOTE`, `AUTONUMBER` and so on). `from` and `to` are `null` for the block markers and for `autonumber`; `activate`, `centralConnection` and `placement` are `null` where the DB sets no such field (notes and `autonumber`). The `message` of an `autonumber` item is `{ start, step, visible }`, with `null` for a number the text left out.
- `createdActors`, `destroyedActors`: the actor id to the number of messages before its creation or destruction.

The model leaves out the second copy of each note that the DB keeps in `notes`, the top-level `actorKeys` (the order of `actors`), the state that only rendering or the parser uses (`actorCnt`, `lastCreated`, `lastDestroyed`, `currentBox`, `sequenceNumbersEnabled`) and `answer`, which `apply` never sets. Message, note, block and actor texts are raw, with entities as placeholders (`#quot;` is `ﬂ°quot¶ß`); the title, the accessibility texts, the box title and the `links` and `properties` texts are sanitized ([canonical-model.md](../canonical-model.md#sequence)).

`links` is a `JsObject`, which serializes in the key order of a JavaScript object: array indices ascending first, then the other keys in insertion order. The reference lists an actor's links in its menu in that order. The exporter and the `canonical` example write the links as `[key, value]` pairs, so the differential run compares the order.

## Parsing

**Lexer.** `lexer.rs` runs the rule table of the Jison grammar in its written order; the first rule that matches wins, not the longest. It has the states `INITIAL`, `ID`, `ALIAS`, `LINE`, `CONFIG`, `acc_title`, `acc_descr` and `acc_descr_multiline`, a stack of them (`scan.rs`), and Jison's implicit word boundary after a keyword literal. Keywords are case-insensitive. The ACTOR rule accepts any run of characters that does not start an arrow, so `A-B` is one actor name.

**Grammar.** `grammar.rs` is recursive descent with one token of lookahead. It builds the same list of items as the Jison actions (`addParticipant`, `addMessage`, `activeStart`, `loopStart`, …); the DB applies them in order after the whole parse, so a syntax error wins over a DB error. The actions that run during the parse in the reference (`setDiagramTitle`, `setAccTitle`, `setAccDescription`, `parseMessage`, `parseBoxData`) run here as well. A box holds only participant statements.

**DB.** `db.rs` follows `sequenceDb.ts` method by method, and its errors carry the reference's text, with the position of the item added: creating an existing id, a message after `create` or `destroy` that does not involve the actor, an actor in two boxes, ending an activation that is not open, and a YAML error in `@{ … }`.

**Pipeline.** `parse_with` runs the steps of `Diagram.fromText`: front matter, directives, comment lines, entity encoding and a final line break. `Options::wrap` is the value of `autoWrap()`: the facade reads it from a top-level `wrap`, then `sequence.wrap`, else `false`.

Quirks of the reference that the parser keeps on purpose:

- **Blanks swallow a line break.** In `INITIAL`, `\s+` comes after `[\n]+`, so a line that ends in blanks loses its line break as a token and the statement before it has no `NEWLINE`.
- **A lone `/`, `\`, `(`, `)`, `<` or `>` at the start of a token is `INVALID`,** and a line that is only that is accepted and dropped. Where a statement needs an actor, `INVALID` is a syntax error: `participant A:B` fails.
- **Re-declaring an actor with a description overwrites it.** `links` and `properties` are reset, `prevActor` is the previous declaration (the same actor for a repeat), and the previous actor's `nextActor` can point to itself. An implicit re-reference (an actor in a message) keeps the record but still assigns the box.
- **`box #color Team` is a comment:** the box has no name and the color is `transparent`. A color is valid when Chromium's `CSS.supports('color', …)` accepts it. The harness's rule is the function `cssSupports` of `export-sequence.ts`, and the parser applies the same rule: named colors, `transparent`, `currentcolor`, the CSS-wide keywords, and `rgb`, `rgba`, `hsl` and `hsla` with CSS numbers.
- **The error for a created or destroyed participant prints `undefined`** for the name, as the reference reads `.name` of an id string.
- **The `end` of a `break` keeps no text,** and its message is `""`.
- **`title` takes one character after the keyword,** so `title  x` keeps a leading blank. `accTitle:` followed by a line break takes the next line as its value. `accTitle` and `accDescr` keep `;` and `#`.
- **`details` reads an element of the page,** so it is a no-op here. `links` replaces `&equals;` and `&amp;` after sanitizing, which never matches the placeholders.
- **Error positions** count the lines of the input. A comment line that `cleanupComments` removes does not count, so a position after one is a line too small.

## Layout and rendering

The renderer ports `sequenceRenderer.ts`, `svgDraw.js`, `styles.js` and `actorBands.ts`. It follows the reference's three passes: the layout of widths and margins (`layout.rs`: `getMaxMessageWidthPerActor`, `calculateActorMargins`, `addActorRenderingData`, `calculateLoopBounds`, `buildNoteModel`, `buildMessageModel`), a loop over the messages that bounds every item and draws notes and blocks (`mod.rs`, `bounds.rs`, `blocks.rs`), and the drawing of the actor rows and the messages (`actors.rs`, `messages.rs`). The modules also hold the configuration (`conf.rs`), the state of one render (`model.rs`), the definitions of arrowheads, icons and the drop shadow (`markers.rs`, `icons.rs`), the labels (`text.rs`) and the style sheet (`style.rs`).

- **Looks.** The default look is `neo`, whose participants sit on a band of fixed height (`actorBands.ts`: a 44 px glyph band, with 6 px between glyph, label and lifeline) and have a drop shadow. `compat: true` keeps the reference's row-spanning boxes; the [default look](#default-look) fits each box to its name, its header bottom and footer top on the shared lifeline datum. Notes have no neo shadow. `classic` draws each shape at its legacy coordinates and takes its height from the shape's box.
- **Actor types.** `participant`, `actor` (the stick figure), `boundary`, `control`, `entity`, `database`, `collections` and `queue`. An actor of another type draws nothing and keeps its height. The `entity` group has the class `actor`, not `actor-man`.
- **Icon definitions.** The unused computer, database and clock symbols are emitted only in `compat` to match Mermaid's DOM. Database participants draw their cylinder directly in both renderings.
- **Messages and markers.** Every `LINETYPE` maps to a line, a dash pattern and a marker at the start, the end or both; self messages are a curve, or three segments with `rightAngles`. Central connections are circles, `autonumber` is a marker and a number in 12 px, 9 px above three digits and 7 px above five. The numbers are rounded to two decimals at every step.
- **Bounds.** `bounds.rs` keeps one depth counter for the open blocks and the open activations, as `updateBounds` does, so an activation can get a depth of zero or less. A block with no bounded content draws no frame or background. A message at x = 0 does not widen its blocks (a zero coordinate is false in `calculateLoopBounds`). `endActivation` for an actor with no activation removes the last activation of any actor.
- **Text.** Text is measured as whole pixels: the width of a line is the rounded `getBBox` width, a height is the rounded ascent plus the rounded descent per line. Texts are measured as the parser encodes them, with the placeholders, and the whole document is decoded at the end (`mermaidAPI.ts`). Messages, notes and blocks are placed as `drawText` places them; actor and box labels as `byTspan`. Actor, note and message text is set at the top-level `fontSize` (16 px by default) in the embedded subset of the top-level font family, inherited from the SVG root, whatever `actorFontSize` and its siblings say, because `setConf` copies the top-level values over them.
- **Order of the root's children.** d3's `lower()` moves an element to the front of its parent, so the renderer keeps two lists, the lowered children and the others, and writes them in the reference's order.
- **Root.** The root has `width="100%"` and a `max-width` with `useMaxWidth`; the viewBox starts at the content's left edge minus `diagramMarginX` and has extra height for the title and for the neo footers. The root's `font-size` is the theme's `fontSize` (14 px in the redux themes), not the 16 px of the text.
- **Menus.** An actor with `links` or `properties` gets a popup menu drawn hidden (`display: none`), listed in the key order of its links; `forceMenus` shows them. An actor with links whose type draws no box throws, as the reference reads the `class` of an undefined box.
- **Style sheet.** The rules of `styles.js` and the neo rules, scoped to the diagram's id, with the colors as custom properties and the same colors on the elements as attributes ([0011](../decisions/0011-themes-as-css-variables.md)).

## Differences from Mermaid

- **No click handlers.** The `onclick` and `cursor` of an actor with links are not written ([0006](../decisions/0006-rust-only-no-browser.md)); the menus are in the SVG.
- **Math is not rendered.** A text with `$$` is drawn as written; math in labels is out of scope ([0009](../decisions/0009-svg-text-labels.md)).
- **Labels are always `byTspan`.** The reference selects `fo` or `old` with a `textPlacement` that the configuration schema does not have.
- **Marker URLs are relative** (`url(#id-arrowhead)`). The reference's absolute form reads `window.location`, which a server render lacks.
- **`themeCSS` is not applied.**
- **The lifeline counter starts at zero for every render.** The reference's `actorCnt` is module state that carries over between renders in one page. Only the ids of lifelines and menus differ.
- **The text memo lives for one render.** The reference's lives as long as its page, so a key collision across renders is not reproduced (see Learnings).
- **Text is measured in the configured font only.** The reference measures each text in `sans-serif` and in the configured font and keeps the `sans-serif` result only when it is larger in width, height and line height at once ([0010](../decisions/0010-text-measurement-and-fonts.md)). ferrigura has no system `sans-serif` face. On macOS the reference keeps the configured font for every text probed (`tools/port/text/common-fixture.ts`).
- **Colors are custom properties** with attribute fallbacks, and only the two redux themes ship ([0011](../decisions/0011-themes-as-css-variables.md)).

## Known gaps

- The box color rule is the harness's own function, not Chromium's `CSS.supports`; CSS system colors are not in it.
- The `details` statement does nothing, because it needs a page element.
- An `@icon` of an actor is not drawn at any security level but `loose` and `sandbox`: the reference's DOMPurify pass has no `use` in its allow-list, and ferrigura does the same.
- The `sans-serif` measurement is not reproduced, and the reference's choice has been probed on macOS only; on Linux and Windows the system `sans-serif` may be larger.

## Checking it

- `pnpm -C tools/port port:diff sequence` compares the canonical models on every input: the fixtures, the string literals and docs of the reference, and the cases in `tools/port/cases.ts` (which has links in unsorted order, repeated keys and array-index keys). The exporter runs the reference's `preprocessDiagram`, `encodeEntities`, parser and `SequenceDB` with the configuration steps of `mermaidAPI`.
- `pnpm -C tools/port port:diff config` covers the `sequence` section.
- `pnpm -C tools/port port:geometry sequence` renders every fixture with both sides in Chromium and compares every element, paired by its structural key, within 0.05 px; fixtures in both looks are included.
- The Rust specs: `crates/ferrigura-syntax/tests/sequence_parse_spec.rs`, `sequence_statements_spec.rs`, `sequence_db_spec.rs` and `sequence_keyword_actors_spec.rs` port the parse and DB blocks of the reference's specs, with a test per quirk. `crates/ferrigura-render/tests/sequence_render_spec.rs` ports the rendering blocks, and the bounds and `drawText` unit tests are in `bounds.rs` and `text.rs`.

## Learnings

- **Sizes are whole pixels.** `calculateTextDimensions` rounds each line's `getBBox` width and height, and wrapping compares those integers with the maximum width, so one pixel moves a line break.
- **The configured fonts never apply.** `setConf` copies the top-level `fontFamily` and `fontSize` over the section's three font groups, so the reference draws actor and note text at 16 px with the top-level family. Following the schema's 14 px fails every fixture that has an actor.
- **`look` and `theme` resolve section first.** `readAppearance` takes the section's value before the top-level value, layer by layer, so a diagram without an override is `neo` with `redux-color`, and `%%{init: {"look": "classic"}}%%` keeps the theme.
- **A memo key can collide.** The reference memoizes `calculateTextDimensions` and `wrapLabel` by a string built from the arguments, and two different requests can build the same key; the second then gets the first result. `TextMemo` keeps the same keys per render so that the same collisions happen.
- **Ids depend on the page in the reference.** `actorCnt` is never reset, so a second render in one page continues at `actor3`. A harness that compares ids must render each fixture in a fresh page; the geometry key does not use ids.
- **DOMPurify sees the output.** Every security level but `loose` and `sandbox` sanitizes the SVG string, which drops `use` elements.
- **Lowered groups change the document order.** The reference draws the `rect` backgrounds and the lifeline groups and moves them to the front of the root with `lower()`. The geometry key counts siblings in document order, so an element in the wrong place shows as a difference.
- **The unknown actor type is quiet.** The switch in `drawActor` has no default, so the diagram still reserves the actor's column.

## Font inputs

The resolved global `fontFamily` supplies actor, note, and message roles, as the reference’s top-level configuration overrides their section families. `actorFontWeight`, `noteFontWeight`, and `messageFontWeight` select the supplied design for each role. With host-supplied fonts, each selected family list must contain a registered family; fallback uses only registered files. Diagram text only selects names and never loads files. Without explicit registration, the renderer uses the verified defaults ([font contract](../decisions/0010-text-measurement-and-fonts.md)).

Autonumbers use the regular primary independently of `messageFontWeight`. Supplied-font output
inherits the embedded regular root family; compatible no-input output retains the reference's
literal `sans-serif`. The geometry harness pins only the reference's autonumber family to its
explicit fixture, so system sans-serif metrics cannot enter the supplied-font comparison.
