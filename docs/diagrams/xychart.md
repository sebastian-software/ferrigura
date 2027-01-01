# XY Chart

The xychart draws lines and bars over a band or a linear x-axis and a linear y-axis. It starts with `xychart` or `xychart-beta`, optionally followed by `horizontal` or `vertical`. ferrigura parses it with a hand-written scanner and recursive-descent grammar in `ferrigura-syntax/src/xychart/`, and draws it with the type's own renderer in `ferrigura-render/src/xychart/`: a port of Mermaid's chart builder, which lays the chart out with its own arithmetic. The unified renderer and the layout engines are not involved.

## Default look

Ferrigura draws an XY chart in its own look ([0023](../decisions/0023-the-default-rendering.md), [flowchart](./flowchart.md#default-look)). The value axis targets five intervals, with tabular digits and a grid line at each tick. A bar chart whose range starts at zero uses the axis itself as the baseline. Markers follow the line. In mixed plots the bars recede behind the line unless they carry data labels. A single line gets automatic values where space permits if all plots have identical data and no explicit labels are present. A custom `xyChart` group overrides individual theme keys.

An automatic value axis includes zero whenever the chart contains bars, even alongside lines. A chart with only lines keeps the data range. An explicit range always wins.

A bar starts at zero where the value axis holds it, so its length is its value: a positive value stands on the line through zero and a negative one hangs below it, or reaches to the left of it in a horizontal chart. Where the axis has values on both sides of zero, that line is drawn in the weight of an axis line. On an axis that leaves zero out, a bar starts at the edge of the plot, as in the reference. A bar is square at its base and has a corner radius of 7 at its value end, at most its own length.

A data label is as large as the narrowest bar holds across, at most the 16 px of a line's point value; in a horizontal chart it takes 0.7 of the bar's thickness, with the same limit. It stands inside the value end of its bar where the bar is long enough for it, and beyond that end otherwise, in the title's color. A value of zero has no bar and keeps its label. `showDataLabelOutsideBar` puts every label beyond its bar.

| Element             | Default                                                                                                               |
| ------------------- | --------------------------------------------------------------------------------------------------------------------- |
| Bars, lines         | The default's series palette in plot order. A `plotColorPalette` from the site or diagram configuration overrides it. |
| Background          | The default's `background`                                                                                            |
| Title, legend       | The text color. The chart title aligns left at 20 px and weight 600.                                                  |
| Axis titles, labels | The muted `titleColor`                                                                                                |
| Axis lines, ticks   | The node outline's gray                                                                                               |
| Data labels         | The series' text color inside a bar, the text color beside it, unless the theme sets `dataLabelColor`                 |

With `colorScheme: auto` the chart follows the page's color scheme. Viewers without CSS variables use the light colors on the SVG elements. Legend markers use the palette slot of the corresponding plot. A configured plot palette stays fixed.

## Draw animation

The optional [draw animation](../animation.md) render option draws one element
at a time by default, with a speed multiplier instead of a fixed total duration.
Bars grow from their base along the value axis and lines trace their points, following the chart's orientation. A legend entry's marker and label appear when its series starts drawing. Axes, background, and title stay visible.
The SVG carries its own CSS, contains no script, and shows the complete diagram
when the viewer requests reduced motion.

## Model

`ferrigura_model::xychart::XyChartDiagram` (`ferrigura-model/src/xychart.rs`) is the DB's state after the parse, before the chart builder runs ([canonical-model.md](../canonical-model.md#xychart) has the conventions that hold for every type):

- `orientation`: `horizontal` or `vertical`. The header keyword wins when it is given, else `xyChart.chartOrientation` of the resolved configuration.
- `title`, `accTitle`, `accDescr`: sanitized, `""` when absent. The title is the DB's `getDiagramTitle()`.
- `xAxis`: `{type: "band", title, categories}` or `{type: "linear", title, min, max}`.
- `yAxis`: `{type: "linear", title, min, max}`. Without a declared range it covers the data; with no plot it is `Infinity` to `-Infinity`, written as the sentinel strings.
- `plots`: in declaration order, either `{type: "line", title, strokeFill, strokeWidth: 2, data, pointLabels?}` or `{type: "bar", title, fill, data}`. `data` is a list of `[x, y]` pairs: `x` is a string (the category, or JavaScript's `String` of the linear position, such as `1.6666666666666667` or `1e-7`), `y` a number or `null` for a category the data does not reach. `pointLabels` is present only when some label is not empty, and holds `""` for the unlabeled points.
- The colors (`strokeFill`, `fill`) are entries of the `plotColorPalette` of the theme the configuration resolves to, one per plot, counting lines and bars alike.

Left out: the plot counter, the two flags that record a declared axis, the measuring group and the configuration itself.

## Parsing

`xychart/mod.rs` runs the steps `Diagram.fromText` runs before the Jison lexer (front matter, directives, comment lines, entity encoding, a final line break), builds the DB with the resolved orientation and palette, sets the front matter title, and then runs the grammar. The facade supplies those settings from the merged site and diagram configuration. The standalone parser resolves the diagram configuration with site defaults. The grammar makes the DB calls in the order the Jison reductions make them.

`scanner.rs` ports `xychart.jison` rule by rule, in the order Jison generates them, with its start conditions (axis data, band data, data, data inner, the accessibility states, the quoted string). The first rule that matches wins, not the longest, and keywords are case-insensitive. The scanner reproduces Jison's end-of-input handling: after the input is empty it reads the rules once more at the end, then returns a raw end symbol that no production accepts. A text that ends inside an accessibility value or a quoted string is therefore rejected or gets an empty value, as in the reference.

Quirks of the lexer and grammar that ferrigura keeps:

- A keyword (`title`, `x-axis`, `y-axis`, `line`, `bar`, `xychart`) needs a word boundary after it, so `line titleX [1]` has the plot title `titleX`. The words `vertical` and `horizontal` have none, so `title verticalX` is an error. The orientation word is compared as typed: `HORIZONTAL` is vertical.
- Unquoted text keeps one space where blanks separated two words and none where they touched, as in Mermaid 13: `title My   Chart 2` is `My Chart 2`, `title R&D-2024` stays `R&D-2024`. A line break after a blank reads as one space; one with no blank before it ends the statement. Digits in text are NUM tokens and join the text; the number rule applies only inside axis data and plot data, where `+1.3`, `.6`, `-.34` and `012` (12) are numbers and `5.` and `1e3` are errors.
- A quoted string may span lines. An empty string gives no token (the closing quote pops the state before the string rule runs), so `title ""` is an error while `title " "` is accepted. A backtick outside quotes is a lexical error; Mermaid's Markdown-string rule is garbled by Jison and never matches a text a reader writes.
- Statements need no line break between them (`line [1, 2] bar [3, 4]`), and `;` is a line break. The header may be left out. `accTitle:` and `accDescr:` take the rest of the line; `accDescr { … }` keeps its lines and collapses blank runs.
- An axis or band given without a title sets the axis title to `""`; a title given with the data is set after the axis setter.
- A plot with no data (`line []`) is a parse error; a diagram with a title and no plot parses and fails when drawn, with Mermaid 13's message `No Plot to render, please provide a plot with some data`. Mermaid 13 rejects it already at the parse; ferrigura keeps the parse of the 12.4.1 grammar, whose ported spec parses charts without a plot.

The DB keeps these behaviors of `xychartDb.ts`:

- The first plot fixes a linear x-range (`min(prev, 1)` to `max(prev, n)`) and later plots never widen it. A plot declared before a band axis keeps its linear x strings; a band declared first maps the values to the categories in order, cuts longer data (the cut values do not widen the y-range) and gives `null` for missing values.
- Without a declared y-range the parser stores the data minimum and maximum. The renderer uses the separate range declaration flag to include zero for bars. A declared range stays, data outside it is kept, and `y-axis 10 --> 0` keeps min 10 and max 0.
- Linear x positions are `String(min + i * step)` with `step = (max - min) / (n - 1)`; a one-point plot is `"1"` (or `String(min)`), and `x-axis 0 --> 0` gives `"0"` everywhere. Duplicate categories are kept.
- Bar labels are dropped, line labels are kept.
- The grammar's `title` replaces the front matter's even when it is blank.
- The text setters sanitize with the DB's `sanitizeText`; `sanitize.rs` ports the first DOMPurify pass, which is all the default configuration leaves of the second.

## Layout and rendering

`render` takes a `Context<XyChartDiagram, XYChartConfig>`, reads the `xyChart` section and the theme's `xyChart` tokens (`config.rs`), and builds the shapes with the chart builder (`builder/`), which ports `chartBuilder/`:

- `mod.rs` is the orchestrator: the components are created in the order title, plot, legend, x-axis, y-axis, space is reserved in the order the reference does it (vertical or horizontal), and the drawable elements come out title, plots, legend, x-axis, y-axis. The plot first reserves `plotReservedSpacePercent` of the width and the height, floored, and takes what the other components leave.
- `axis.rs` has the band and linear axes: `scaleBand` and `scaleLinear` with their ticks and outer padding, label rotation, and the drawing of the left, bottom and top axes. `title.rs`, `legend.rs` and `plot.rs` are the title, the legend and the bar and line plots; `text.rs` measures; `interfaces.rs` holds the shared types.
- `mod.rs` of the renderer writes the SVG: the root and the style sheet, the shapes as `rect`, `path` and `text`, and the data labels of bars. The d3 subset (number text, band and linear scales, ticks, the linear line, the ordinal scale) is in `ferrigura-render/src/common/d3/`, shared with the other renderers.

The texts of the chart are written as SVG `<text>` with the resolved face, embedded by default ([0009](../decisions/0009-svg-text-labels.md), [0010](../decisions/0010-text-measurement-and-fonts.md)). The title, the axis titles, the category labels and the legend read `<br>`, a written `\n` and tags as Mermaid 13 does, and a text written in backticks as Markdown ([0028](../decisions/0028-label-text-as-mermaid-13-reads-it.md)); the builder measures such a text with its lines, so the space it reserves grows. A number stays plain text. A text that reads as one plain line is drawn as before.

## Differences from Mermaid

- **Measurement.** The reference measures each text in the browser and divides the box by the scale of the SVG on the screen. ferrigura has no screen, and takes a 1200 px container: a chart wider than 1200 px is scaled to 1200 px, and each text is laid out at `fontSize * scale` and its box divided by the scale again (`screen_scale` in `config.rs`).
- **Themes.** Only the shipped themes exist ([0011](../decisions/0011-themes-as-css-variables.md)): a configured theme that is not shipped takes the palette of `redux-color`, or of `redux-dark-color` for a name that ends in `dark`.
- **Numeric strings.** A `titlePadding` written as the string `"5"` is read as 5. The reference concatenates it in the translate of an axis title (`translate(05, …)`).
- **Text without glyphs.** A character the default faces lack is measured with the face's `.notdef`, where the reference measures a system fallback font.
- **Detector.** `xychartfoo` is not an xychart: ferrigura ends the detector at a word boundary.
- **Bars.** The reference starts every bar at the edge of the plot, which the axes stand off by their outer padding: a bar is longer than its value, the bar of the smallest value is as high as the padding, and a negative value reaches up from the edge. ferrigura starts a bar at zero where the axis holds it ([default look](#default-look)).
- **Data labels.** The reference sizes a label to the width of its bar with no upper bound and shrinks it until it fits the bar's length, down to nothing, and labels the rectangle of a legend marker as it labels a bar. ferrigura bounds the size, moves a label that does not fit beyond its bar, and labels the bars alone.

## Known gaps

- The chart builder's unit specs in Mermaid (`chartBuilder/*.spec.ts`) are not ported: they measure without a DOM group, a fallback ferrigura never takes. The fixtures check the layout.

## Checking it

- The [facade tests](../../crates/ferrigura/tests/rendering.rs) check rendered orientation and palette.
- The Rust specs: `ferrigura-syntax/tests/xychart_parser_spec.rs` and `xychart_db_spec.rs` cover parsing and DB behavior; `ferrigura-render/tests/xychart_render_spec.rs` pins the renderer output (below), the base of the bars and the size and place of their labels; `builder/text.rs` tests measurement against probed boxes.

## Learnings

- **The box of a text is the union of its glyph outlines, not its advance.** `getBoundingClientRect` of the tspan gives a width that exceeds the advance for glyphs that overhang it (`j`, `q`, `jan`, `jun`), and the layout reads it: outer padding, title center and legend width move by up to a pixel. The height is a whole number of pixels, except at 16 px where Chromium gives a float32 (`20.000001907348633`), 2e-6 off ferrigura's 20. `ferrigura_text::measure_box` implements the glyph box.
- **Chromium lays SVG text out at a size floored to 1/100 px**, so the measurement does the same (`laid_out_size`).
- **Bar labels use the value of their own bar.** The reference reads `plots[0]` even when the first plot is a line. Ferrigura skips missing values. A chart without plots still fails to render.
- **The data label color is `#131300` in every theme of the reference.** The shipped themes do not set `dataLabelColor`, so the DB merges it from the classic default theme. The default look sets its own.
- **A bar with no value** has no `y` and `height="NaN"`; a horizontal bar below an axis minimum of zero has a negative width; both are written as the reference's `rect`, which no viewer draws. Duplicate categories and plots before a band axis sit at the first position.
- **Outer padding** applies at both ends of an axis except at the start of a bar chart's value range when that start is zero. On a linear x-axis the bar width follows the tick distance, not the point distance. A band axis with one category puts it in the middle, and a zero-width domain maps everything to the middle.
- **The outer padding is set before the fit check** of the labels: a row of labels that does not fit is hidden, but its padding still moves the plot.
- **Line paths are rounded to three decimals** (d3-path `digits` 3), axes and bars are not; a single-point line is closed with `Z`; a `NaN` coordinate is written as `NaN`.
- **The left axis line has the class `axisl-line`**, a typo of the reference that ferrigura keeps.
- **The root is always `width="100%"`**: the reference passes `useMaxWidth` as a literal `true`.
- **The DOM keeps an empty `<g>` before `main` and an empty `g.mermaid-tmp-group` last**, as the reference writes them.
- **Text is written escaped, and the entity placeholders are decoded on the markup**: a title `A &amp; B` appears as `A &amp;amp; B`, and `#quot;hi#quot;` reads as `"hi"`.
- **An inverted y-range** (`y-axis 10 --> 0`) puts 0 at the top, and the labels are still written in ascending order.

## Font inputs

Axis labels and titles and legend measurements use the regular design of the resolved global `fontFamily`. With host-supplied fonts, each selected family list must contain a registered family; fallback uses only registered files. Diagram text only selects names and never loads files. Without explicit registration, the renderer uses the verified defaults ([font contract](../decisions/0010-text-measurement-and-fonts.md)).
