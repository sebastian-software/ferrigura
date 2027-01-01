//! Labels as SVG text: a port of `createText` in `packages/mermaid/src/rendering-util/createText.ts`
//! on its `htmlLabels: false` path, with `handle-markdown-text.ts` and `splitText.ts`.
//!
//! A label is split into lines of words, each word in its own face (bold or italic from Markdown or
//! the label's style), wrapped at the given width as the reference wraps, and measured with
//! `ferrigura-text`. The SVG keeps the reference's structure (one `tspan.text-outer-tspan` per line,
//! one `tspan.text-inner-tspan` per word) but places every run at an explicit `x` with
//! `text-anchor` start (decisions 0009 and 0010). See
//! `docs/diagrams/flowchart.md#labels`.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::ops::Deref as _;

use ferrigura_model::flowchart::LabelType;
use ferrigura_text::{
    Face, FontStyle, FontWeight, Run, Script, TextError, TextFormat, layout_width, measure,
    measure_line_metrics, split_wide_word, text_box,
};

use super::geom::{BBox, Point};
use crate::RenderError;
use crate::common::decode_entities;
use crate::fonts::FontFace;
use crate::svg::{escape_into, label_text_into, push_number};
use ferrigura_syntax::label::{
    BOLD, CODE, ITALIC, Piece as TextPiece, STRIKE, SUB, SUP, UNDERLINE, label_lines, label_source,
};

/// The line height of labels, in ems: `lh` in `createFormattedText`.
const LINE_HEIGHT: f64 = 1.1;

/// The padding of the background rectangle on each side, in pixels: `padding` in
/// `createFormattedText`.
const BACKGROUND_PADDING: f64 = 2.0;

/// Where the lines of a label are anchored on `x = 0`, as `text-anchor` places them in the reference.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Anchor {
    /// Every line is centered on `x = 0`: node labels, which the stylesheet centers, and edge
    /// labels, which carry `text-anchor="middle"`.
    #[default]
    Middle,
    /// Every line starts at `x = 0`, as in a cluster title, which has no `text-anchor`.
    Start,
    /// Every line starts at `x = 0`, and the label group is not shifted by half its width: the use
    /// case's labels, whose stylesheet centers nothing and whose `labelHelper` translates only in y.
    Origin,
}

/// What to lay out: the arguments of `createText`.
#[derive(Debug, Clone)]
pub struct LabelSpec<'a> {
    /// Explicit local fonts and the configured family for this label.
    pub fonts: crate::fonts::FontContext,
    /// The label text, as the model holds it.
    pub text: &'a str,
    /// How the text is written: plain, a string, or Markdown.
    pub label_type: LabelType,
    /// The width at which lines wrap; `f64::INFINITY` never wraps.
    pub width: f64,
    /// `createText`'s `isNode`. Node labels and cluster titles set it; edge labels do not.
    pub is_node: bool,
    /// Where the lines are anchored on `x = 0`. The lines of a node or edge label are centered, and
    /// those of a cluster title start there.
    pub anchor: Anchor,
    /// Whether the lines wrap at the font size the label's style declares. A node label is wrapped
    /// inside the element that carries its style (`labelHelper`'s label group), so the wrap sees the
    /// style's size; an edge label and a cluster title wrap in an unstyled container.
    pub wrap_in_style: bool,
    /// Whether a background rectangle is drawn behind the text (edge labels).
    pub add_background: bool,
    /// The label's style declarations (`key:value`), from which the font size, weight and style
    /// are read.
    pub styles: &'a [String],
    /// The font size in pixels when the style does not set one.
    pub font_size: f64,
    /// `createText`'s `isTitle`: the lines take the class `title-row` rather than `row`. The state
    /// diagram's `rectWithTitle` lays out its title and its rows this way (`createLabel`).
    pub title: bool,
}

/// One word or styled run of a line, placed.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelRun {
    /// The exact face measured for this run, retained through SVG embedding.
    pub face: crate::fonts::FontFace,
    /// The text, with the leading space the reference gives every word after the first.
    pub text: String,
    /// The weight.
    pub weight: FontWeight,
    /// The style.
    pub style: FontStyle,
    /// The x of the run's start, in the label's coordinates.
    pub x: f64,
    /// The measured width.
    pub width: f64,
    /// The run's place on the line and its lines.
    pub format: TextFormat,
    /// The size the run is drawn at, when it is not the label's: a sub- or superscript.
    pub size: Option<f64>,
    /// How far the run's baseline lies above the line's, in pixels.
    pub rise: f64,
    /// Whether the run is a code span drawn in the monospace family.
    pub code: bool,
    /// The face of the space the run starts with, when it is not the run's own: a code span after
    /// text sets that space in the text face.
    pub lead: Option<crate::fonts::FontFace>,
}

/// One line of a label.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelLine {
    /// The runs, left to right.
    pub runs: Vec<LabelRun>,
    /// The width of the line.
    pub width: f64,
    /// The baseline's y, in the label's coordinates.
    pub baseline: f64,
}

/// A laid-out label.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelLayout {
    /// The lines, top to bottom.
    pub lines: Vec<LabelLine>,
    /// The box `getBBox` gives for the label's `<text>`, in the label's coordinates.
    pub bbox: BBox,
    /// The background rectangle, when the spec asked for one: `bbox` padded by 2 on every side.
    pub background: Option<BBox>,
    /// The font size of the text.
    pub font_size: f64,
    /// Whether the lines are `title-row`s (`createText`'s `isTitle`) rather than `row`s.
    pub title: bool,
    /// Where the lines are anchored on `x = 0`, as the spec asked.
    pub anchor: Anchor,
}

impl LabelLayout {
    /// A label without text that measures `bbox`, for tests of the code that consumes labels.
    #[must_use]
    pub fn of_box(bbox: BBox) -> Self {
        Self {
            lines: Vec::new(),
            bbox,
            background: None,
            font_size: 16.0,
            title: false,
            anchor: Anchor::Middle,
        }
    }

    /// The runs of the label, to subset the fonts for.
    #[must_use]
    pub fn text_runs(&self) -> Vec<Run<'_, '_>> {
        self.lines
            .iter()
            .flat_map(|line| &line.runs)
            .flat_map(|run| {
                let WordRuns { runs, len } = word_runs(&run.text, &run.face, run.lead.as_deref());
                runs.into_iter().take(len)
            })
            .collect()
    }

    /// The label's SVG: the `<g>` that `createFormattedText` returns, with the background
    /// rectangle and the text. `text_style` is the inline style of the `<text>` element.
    #[must_use]
    pub fn svg(&self, text_style: &str) -> String {
        self.svg_with(text_style, "")
    }

    /// [`LabelLayout::svg`] with the attributes of the `<g>` that `createText` returns, such as the
    /// `transform` that the reference sets on it (`rectWithTitle.ts`). `attributes` starts with a
    /// space, or is empty.
    #[must_use]
    pub fn svg_with(&self, text_style: &str, attributes: &str) -> String {
        self.svg_parts(text_style, attributes, "")
    }

    /// [`LabelLayout::svg_with`] with the attributes of the `<text>` as well: the reference sets a
    /// `transform` on the `<text>` of a `rectWithTitle` title and rows (`rectWithTitle.ts`).
    #[must_use]
    pub fn svg_parts(&self, text_style: &str, group: &str, text: &str) -> String {
        let mut out =
            String::with_capacity(self.estimated_svg_len() + group.len() + text.len() + 64);
        self.write_svg_parts_into(&mut out, text_style, group, text);
        out
    }

    pub(crate) fn write_svg_into(&self, out: &mut String, text_style: &str) {
        self.write_svg_parts_into(out, text_style, "", "");
    }

    fn estimated_svg_len(&self) -> usize {
        let runs: usize = self.lines.iter().map(|line| line.runs.len()).sum();
        96 + self.lines.len() * 96 + runs * 112
    }

    fn write_svg_parts_into(&self, out: &mut String, text_style: &str, group: &str, text: &str) {
        out.push_str("<g");
        out.push_str(group);
        out.push('>');
        self.write_background_rect_into(out, "stroke: none");
        self.write_text_element_into(out, text_style, text, false);
        out.push_str("</g>");
    }

    /// [`LabelLayout::svg`] with the style of the background rectangle: `createText` gives an edge
    /// label's background the edge's label style in place of `stroke: none` (`createText.ts`
    /// 391-401).
    #[must_use]
    pub fn svg_with_background(&self, text_style: &str, background_style: &str) -> String {
        self.svg_with_background_in(text_style, background_style, None)
    }

    /// [`LabelLayout::svg_with_background`], with the background drawn as the given box with the
    /// given corner radius when there is one: the chip of an edge label in the default rendering.
    #[must_use]
    pub fn svg_with_background_in(
        &self,
        text_style: &str,
        background_style: &str,
        chip: Option<(BBox, f64)>,
    ) -> String {
        let mut out =
            String::with_capacity(self.estimated_svg_len() + background_style.len() + 128);
        out.push_str("<g>");
        match chip {
            Some((chip, radius)) => {
                out.push_str(r#"<rect class="background" style=""#);
                escape_into(&mut out, background_style);
                out.push_str(r#"" rx=""#);
                push_number(&mut out, radius);
                out.push_str(r#"" ry=""#);
                push_number(&mut out, radius);
                out.push_str(r#"" x=""#);
                push_number(&mut out, chip.x);
                out.push_str(r#"" y=""#);
                push_number(&mut out, chip.y);
                out.push_str(r#"" width=""#);
                push_number(&mut out, chip.width);
                out.push_str(r#"" height=""#);
                push_number(&mut out, chip.height);
                out.push_str(r#""></rect>"#);
            }
            None => self.write_background_rect_into(&mut out, background_style),
        }
        self.write_text_element_into(&mut out, text_style, "", false);
        out.push_str("</g>");
        out
    }

    /// The background rectangle of the label, as `createFormattedText` inserts it in every label:
    /// sized to the text plus the padding when the label has a background, else empty.
    #[must_use]
    pub fn background_rect(&self) -> String {
        let mut out = String::with_capacity(112);
        self.write_background_rect_into(&mut out, "stroke: none");
        out
    }

    /// Appends the background rectangle with the given style directly into `out`.
    fn write_background_rect_into(&self, out: &mut String, style: &str) {
        out.push_str(r#"<rect class="background" style=""#);
        escape_into(out, style);
        if let Some(background) = self.background {
            out.push_str(r#"" x=""#);
            push_number(out, background.x);
            out.push_str(r#"" y=""#);
            push_number(out, background.y);
            out.push_str(r#"" width=""#);
            push_number(out, background.width);
            out.push_str(r#"" height=""#);
            push_number(out, background.height);
        }
        out.push_str(r#""></rect>"#);
    }

    /// The `<text>` element of the label. `translate` is a `transform` on the element, which the
    /// ER entity's centering uses (`erBox.ts` 74-78, 90-94 of `drawRect`); `None` writes none.
    #[must_use]
    pub fn text_element(&self, text_style: &str, translate: Option<Point>) -> String {
        let mut out = String::with_capacity(self.estimated_svg_len());
        self.write_text_element_translated_into(&mut out, text_style, translate, false);
        out
    }

    /// The `<text>` element of the label with each line as one text node, without its word tspans.
    /// The reference's `erBox` does this to a cell whose text has `&lt;` or `&gt;`: its undo step sets
    /// the `textContent` of the line, which replaces the word tspans (`erBox.ts` 370-385 and
    /// `createText.ts` 96-112). The measure is the same, as the words are in one face.
    #[must_use]
    pub fn text_element_flat(&self, text_style: &str, translate: Option<Point>) -> String {
        let mut out = String::with_capacity(self.estimated_svg_len());
        self.write_text_element_translated_into(&mut out, text_style, translate, true);
        out
    }

    fn write_text_element_translated_into(
        &self,
        out: &mut String,
        text_style: &str,
        translate: Option<Point>,
        flat: bool,
    ) {
        let attrs = translate_attribute(translate);
        self.write_text_element_into(out, text_style, &attrs, flat);
    }

    /// Appends the `<text>` element with `attributes` (empty, or starting with a space) after its
    /// style directly into `out`.
    fn write_text_element_into(
        &self,
        out: &mut String,
        text_style: &str,
        attributes: &str,
        flat: bool,
    ) {
        let line_class = if self.title { "title-row" } else { "row" };
        // The text takes the family of its first run that is not code, so that the runs which
        // name no family of their own (the default text faces) draw in it.
        let first_family = self
            .lines
            .iter()
            .flat_map(|line| &line.runs)
            .find(|run| !run.code)
            .and_then(|run| run.face.css_reference());
        out.push_str(r#"<text y="-10.1" text-anchor="start" style=""#);
        escape_into(out, text_style);
        if let Some(family) = first_family {
            out.push_str(";font-family:");
            escape_into(out, &family);
            out.push(';');
        }
        out.push('"');
        out.push_str(attributes);
        out.push('>');
        for line in &self.lines {
            // Every line starts at its own x, with `text-anchor` start, so the browser never
            // aligns it by its own measure (decision 0010).
            out.push_str(r#"<tspan class="text-outer-tspan "#);
            out.push_str(line_class);
            out.push_str(r#"" x=""#);
            push_number(out, line.runs.first().map_or(0.0, |run| run.x));
            out.push_str(r#"" y=""#);
            push_number(out, line.baseline);
            out.push_str(r#"" text-anchor="start">"#);
            if flat {
                if line.runs.len() == 1 {
                    let run = &line.runs[0];
                    label_text_into(out, &run.text, &run.face);
                } else if let Some(first) = line.runs.first() {
                    let total_len: usize = line.runs.iter().map(|run| run.text.len()).sum();
                    let mut text = String::with_capacity(total_len);
                    for run in &line.runs {
                        text.push_str(&run.text);
                    }
                    label_text_into(out, &text, &first.face);
                }
                out.push_str("</tspan>");
                continue;
            }
            write_line_runs(out, line, None);
            out.push_str("</tspan>");
        }
        out.push_str("</text>");
    }
}

/// Appends the `tspan` of each run of `line`, with its face, format and place, moved by `offset`
/// (none for a label laid out where it is drawn). A line with a raised or lowered run writes the
/// baseline of every run.
pub(crate) fn write_line_runs(out: &mut String, line: &LabelLine, offset: Option<Point>) {
    let shifted = line.runs.iter().any(|run| run.rise != 0.0);
    let mut previous: Option<&'static str> = None;
    for run in &line.runs {
        out.push_str(r#"<tspan font-style=""#);
        out.push_str(run.style.css_keyword());
        out.push_str(r#"" class="text-inner-tspan" font-weight=""#);
        match run.weight {
            FontWeight::Normal => out.push_str("normal"),
            FontWeight::Bold => out.push_str("bold"),
            FontWeight::Number(weight) => {
                let _ = write!(out, "{weight}");
            }
        }
        out.push('"');
        let own_family = match &run.lead {
            Some(lead) => lead.css_reference(),
            None => run.face.css_reference(),
        };
        if let Some(family) = own_family {
            out.push_str(r#" style="font-family:"#);
            out.push_str(&family);
            out.push('"');
        }
        if let Some(size) = run.size {
            out.push_str(r#" font-size=""#);
            push_number(out, size);
            out.push('"');
        }
        out.push_str(r#" x=""#);
        let x = match offset {
            Some(offset) => run.x + offset.x,
            None => run.x,
        };
        push_number(out, x);
        if shifted {
            out.push_str(r#"" y=""#);
            // To 1/1000 px, as the size and the shift are.
            let y = match offset {
                Some(offset) => line.baseline - run.rise + offset.y,
                None => line.baseline - run.rise,
            };
            push_number(out, (y * 1000.0).round() / 1000.0);
        }
        out.push('"');
        // The space before a word is drawn without the word's lines unless the word
        // before has them too, as the tag that draws them starts at the word.
        let decoration = run.format.decoration();
        // A code span after text sets its space in the text face: the run names the text's
        // family, if it has one, and the code's family on the text after the space.
        let code_family = run.lead.as_ref().map(|_| run.face.css_reference());
        let (lead, body) = match run.text.strip_prefix(' ') {
            Some(body)
                if code_family.is_some() || (decoration.is_some() && previous != decoration) =>
            {
                (" ", body)
            }
            _ => ("", run.text.as_str()),
        };
        if let Some(decoration) = decoration
            && (lead.is_empty() || previous == Some(decoration))
        {
            out.push_str(r#" text-decoration=""#);
            out.push_str(decoration);
            out.push('"');
        }
        out.push('>');
        if lead.is_empty() {
            label_text_into(out, body, &run.face);
        } else {
            out.push_str(lead);
            out.push_str("<tspan");
            if let Some(Some(family)) = &code_family {
                out.push_str(r#" style="font-family:"#);
                out.push_str(family);
                out.push('"');
            }
            if let Some(decoration) = decoration
                && previous != Some(decoration)
            {
                out.push_str(r#" text-decoration=""#);
                out.push_str(decoration);
                out.push('"');
            }
            out.push('>');
            label_text_into(out, body, &run.face);
            out.push_str("</tspan>");
        }
        out.push_str("</tspan>");
        previous = decoration;
    }
}

/// The `transform` attribute of a translation, with its leading space; empty for `None`.
fn translate_attribute(translate: Option<Point>) -> String {
    match translate {
        None => String::new(),
        Some(offset) => {
            let mut out = String::with_capacity(48);
            out.push_str(r#" transform="translate("#);
            push_number(&mut out, offset.x);
            out.push_str(", ");
            push_number(&mut out, offset.y);
            out.push_str(r#")""#);
            out
        }
    }
}

/// Lays out a label as `createText` does.
///
/// # Errors
///
/// Returns an error if a default font cannot be read.
pub fn layout(spec: &LabelSpec<'_>) -> Result<LabelLayout, RenderError> {
    layout_inheriting(spec, None)
}

/// [`layout`], where the runs take their weight from the element above them instead of their own
/// markup: `inherited` is that weight. A class box's rows clear the `font-weight` of their tspans
/// (`shapeUtil.ts` 141-145), so a row takes the weight of its group's style (`bolder`).
///
/// # Errors
///
/// Returns an error if a default font cannot be read.
pub fn layout_inheriting(
    spec: &LabelSpec<'_>,
    inherited: Option<FontWeight>,
) -> Result<LabelLayout, RenderError> {
    layout_in_style(spec, inherited, FontStyle::Normal)
}

/// [`layout_inheriting`] with the style of the label's plain and strong words: the default
/// rendering's class box sets an abstract member in italics.
///
/// # Errors
///
/// Returns an error if a default font cannot be read.
pub fn layout_in_style(
    spec: &LabelSpec<'_>,
    inherited: Option<FontWeight>,
    style: FontStyle,
) -> Result<LabelLayout, RenderError> {
    layout_with(spec, inherited, style, false)
}

/// [`layout`] for the default rendering: a word is never broken inside, unless it is wider than
/// [`crate::style::WHOLE_WORD_LIMIT`] times the wrapping width. A line that holds such a word
/// stays one line, wider than the wrapping width (`docs/decisions/0023-the-default-rendering.md`).
///
/// # Errors
///
/// Returns an error if a default font cannot be read.
pub fn layout_keeping_words(spec: &LabelSpec<'_>) -> Result<LabelLayout, RenderError> {
    layout_with(spec, None, FontStyle::Normal, true)
}

/// The layout of a label; `keep_words` is the default rendering's rule for a word wider than the
/// wrapping width.
pub(super) fn layout_with(
    spec: &LabelSpec<'_>,
    inherited: Option<FontWeight>,
    style: FontStyle,
    keep_words: bool,
) -> Result<LabelLayout, RenderError> {
    measure_label(spec, inherited, style, keep_words, false)
        .map_err(|error| label_error(spec, error))
}

/// Type columns use the bundled mono face or a registered monospace family.
/// A caller providing only a text face can still render the entire diagram with it.
pub(crate) fn layout_type(
    spec: &LabelSpec<'_>,
    style: FontStyle,
) -> Result<LabelLayout, RenderError> {
    measure_label(spec, None, style, false, true).map_err(|error| label_error(spec, error))
}

fn label_error(spec: &LabelSpec<'_>, error: RenderError) -> RenderError {
    match error {
        RenderError::Text(source) => RenderError::Text(ferrigura_text::TextError::Label {
            label: spec.text.to_owned(),
            position: None,
            source: Box::new(source),
        }),
        other => other,
    }
}

fn measure_label(
    spec: &LabelSpec<'_>,
    inherited: Option<FontWeight>,
    style: FontStyle,
    keep_words: bool,
    type_column: bool,
) -> Result<LabelLayout, RenderError> {
    // The style's font size sets the text. A node label is wrapped inside the group that carries
    // its style, so the wrap sees the size. An edge label and a cluster title are wrapped in their
    // unstyled containers, which are the ones with `text-anchor` set or left to the cluster.
    let font_size = declared_font_size(spec.styles).unwrap_or(spec.font_size);
    let wrap_size = if spec.wrap_in_style {
        font_size
    } else {
        spec.font_size
    };

    // The entity placeholders are decoded, then the label is read as Mermaid 13 reads every label
    // (`ferrigura_syntax::label`): written breaks, the drawn tags, character references and, in a
    // Markdown label, emphasis, code spans and list items.
    let decoded = decode_entities(spec.text);
    let source = label_source(&decoded, spec.label_type == LabelType::Markdown, false);
    let read = label_lines(&source.text, source.markup);
    let lines: Vec<Vec<LabelWord>> = read.iter().map(|line| words_of(line)).collect();

    let width = spec.width;
    let fonts: Cow<'_, crate::fonts::FontContext> = spec
        .styles
        .iter()
        .flat_map(|style| style.split(';'))
        .filter_map(|declaration| declaration.split_once(':'))
        .filter(|(property, _)| property.trim().eq_ignore_ascii_case("font-family"))
        .map(|(_, value)| {
            let value = value.trim();
            strip_suffix_ignore_case(value, "!important").map_or(value, str::trim_end)
        })
        .next_back()
        .map_or(Cow::Borrowed(&spec.fonts), |family| {
            Cow::Owned(spec.fonts.with_family(family))
        });
    let normal = if type_column {
        match fonts.mono(FontWeight::Normal, style) {
            Err(ferrigura_text::TextError::Registration(_)) => {
                fonts.face(FontWeight::Normal, style)?
            }
            other => other?,
        }
    } else {
        fonts.face(inherited.unwrap_or(FontWeight::Normal), style)?
    };
    // The faces of the styles the label uses, by their style bits: bold, italic and bold italic in
    // the label's family, and the same four for a code span in the monospace family. A code span
    // in a label without a registered `monospace` family keeps the text face.
    let mut used = [false; 8];
    for word in lines.iter().flatten() {
        let slot = style_slot(word.style);
        used[slot] = true;
        // The space before a code span is set in the text face of its style.
        used[slot & 3] = true;
    }
    let styled = |slot: usize| -> Result<Option<FontFace>, RenderError> {
        if !used[slot] {
            return Ok(None);
        }
        let (weight, slant) = match slot & 3 {
            0 => (inherited.unwrap_or(FontWeight::Normal), style),
            1 => (inherited.unwrap_or(FontWeight::Bold), style),
            2 => (inherited.unwrap_or(FontWeight::Normal), FontStyle::Italic),
            _ => (inherited.unwrap_or(FontWeight::Bold), FontStyle::Italic),
        };
        let mono = if type_column {
            fonts.mono(weight, slant)
        } else if slot & 4 != 0 {
            fonts.code(weight, slant)
        } else {
            return Ok(Some(fonts.face(weight, slant)?));
        };
        let face = match mono {
            Err(ferrigura_text::TextError::Registration(_)) => fonts.face(weight, slant)?,
            other => other?,
        };
        Ok(Some(face))
    };
    let faces = [
        None,
        styled(1)?,
        styled(2)?,
        styled(3)?,
        styled(4)?,
        styled(5)?,
        styled(6)?,
        styled(7)?,
    ];

    let face_for_style =
        |bits: u8| -> &FontFace { faces[style_slot(bits)].as_ref().unwrap_or(&normal) };
    // A face of a code span that is not also a face of the text: without a registered
    // `monospace` family, a code span keeps the text face.
    let is_code = |face: &Face| -> bool {
        let among = |faces: &[Option<FontFace>]| {
            faces
                .iter()
                .flatten()
                .any(|candidate| std::ptr::eq(face, &**candidate))
        };
        among(&faces[4..]) && !std::ptr::eq(face, &*normal) && !among(&faces[..4])
    };

    // The face of the space before a word, when it is not the word's own: the text face of a code
    // span's style, for a code word that follows text (`TEXT_SPACE`).
    let lead_for = |text: &str, face: &Face, leading: bool| -> Option<&FontFace> {
        if !leading || !text.starts_with(TEXT_SPACE) || !is_code(face) {
            return None;
        }
        let slot = (4..8).find(|&slot| {
            faces[slot]
                .as_ref()
                .is_some_and(|candidate| std::ptr::eq(face, &**candidate))
        })?;
        Some(faces[slot - 4].as_ref().unwrap_or(&normal))
    };

    // A word of a line as it is drawn, with its box once it is measured at the label's size.
    struct Piece<'f> {
        text: String,
        face: &'f FontFace,
        lead: Option<&'f FontFace>,
        format: TextFormat,
        measured: Option<(f64, ferrigura_text::Extent)>,
    }
    let piece_of = |word: &LabelWord, leading: bool| {
        let face = face_for_style(word.style);
        Piece {
            text: rendered_word(&word.text, leading),
            face,
            lead: lead_for(&word.text, face, leading),
            format: format_of(word.style),
            measured: None,
        }
    };

    let same_size = wrap_size == font_size;
    let pieces: Vec<Vec<Piece<'_>>> = if width == f64::INFINITY && wrap_size.is_finite() {
        lines
            .iter()
            .map(|line| {
                line.iter()
                    .enumerate()
                    .map(|(index, word)| piece_of(word, index != 0))
                    .collect()
            })
            .collect()
    } else {
        let mut pieces: Vec<Vec<Piece<'_>>> = Vec::with_capacity(lines.len());
        for line in &lines {
            if line.is_empty() && width >= 0.0 {
                pieces.push(Vec::new());
                continue;
            }
            let mut first_pass = Vec::with_capacity(line.len());
            let mut line_pieces = Vec::with_capacity(line.len());
            let mut whole_width = 0.0;
            for (index, word) in line.iter().enumerate() {
                let mut piece = piece_of(word, index != 0);
                let size = piece.format.size(piece.face, wrap_size)?;
                let runs = word_runs(&piece.text, piece.face, piece.lead.map(FontFace::deref));
                if same_size {
                    // An outline error is left to the placement: a font that cannot give a box
                    // can still give the advances that wrap the label.
                    piece.measured = measure_line_metrics(&runs, size).ok();
                }
                let advance = match piece.measured {
                    Some((advance, _)) => advance,
                    None => runs_advance(&runs, size)?,
                };
                first_pass.push(advance);
                whole_width += advance;
                line_pieces.push(piece);
            }
            if whole_width <= width {
                pieces.push(line_pieces);
                continue;
            }
            // The advance of a text of the word that starts a line.
            let starting = |index: usize, text: &str| -> Result<f64, TextError> {
                let word = &line[index];
                let face = face_for_style(word.style);
                let run = Run {
                    text: without_lead(text),
                    face,
                };
                runs_advance(&[run], format_of(word.style).size(face, wrap_size)?)
            };
            let packed = pack_words(
                line,
                width,
                // The default's rule: a word wider than the wrapping width stays one line, up to
                // a bound.
                keep_words.then_some(width * crate::style::WHOLE_WORD_LIMIT),
                &first_pass,
                &starting,
            )?;
            let mut measured = line_pieces.into_iter().map(Some).collect::<Vec<_>>();
            for packed_line in packed {
                pieces.push(
                    packed_line
                        .iter()
                        .enumerate()
                        .map(|(place, packed)| match *packed {
                            Packed::Word(index) => {
                                // The word is drawn as it was measured, unless it lost its space.
                                let same = (place == 0) == (index == 0);
                                match measured[index].take().filter(|_| same) {
                                    Some(piece) => piece,
                                    None => piece_of(&line[index], place != 0),
                                }
                            }
                            Packed::Part(index, text) => {
                                let face = face_for_style(line[index].style);
                                Piece {
                                    text: without_lead(text).to_owned(),
                                    face,
                                    lead: None,
                                    format: format_of(line[index].style),
                                    measured: None,
                                }
                            }
                        })
                        .collect(),
                );
            }
        }
        pieces
    };

    let (lines, bbox) = {
        let mut placed_lines = Vec::with_capacity(pieces.len());
        let mut bbox: Option<BBox> = None;
        let mut last_metrics: Option<(*const Face, Script, ferrigura_text::TextBox)> = None;
        for (index, line) in pieces.into_iter().enumerate() {
            let baseline = font_size * (1.0 + LINE_HEIGHT * index as f64);
            let mut placed = Vec::with_capacity(line.len());
            let mut width_sum = 0.0;
            let mut blank = true;
            for piece in line {
                let (run_width, ink) = match piece.measured {
                    Some(measured) => measured,
                    None => measure_line_metrics(
                        &word_runs(&piece.text, piece.face, piece.lead.map(FontFace::deref)),
                        piece.format.size(piece.face, font_size)?,
                    )?,
                };
                if blank && piece.text.bytes().any(|b| b != b' ') {
                    blank = false;
                }
                width_sum += run_width;
                placed.push((piece, run_width, ink));
            }
            let mut x = match spec.anchor {
                Anchor::Middle => -width_sum / 2.0,
                Anchor::Start | Anchor::Origin => 0.0,
            };
            let mut runs = Vec::with_capacity(placed.len());
            for (piece, run_width, ink) in placed {
                let Piece {
                    text,
                    face,
                    lead,
                    format,
                    ..
                } = piece;
                let face_ptr = std::ptr::from_ref::<Face>(face);
                let size = format.size(face, font_size)?;
                let rise = format.rise(face, font_size)?;
                let metrics = match last_metrics {
                    Some((ptr, script, metrics)) if ptr == face_ptr && script == format.script => {
                        metrics
                    }
                    _ => {
                        let metrics = text_box(face, size)?;
                        last_metrics = Some((face_ptr, format.script, metrics));
                        metrics
                    }
                };
                let run_box = BBox::new(
                    x + ink.left,
                    baseline - rise - metrics.ascent,
                    ink.width(),
                    metrics.height,
                );
                if !blank {
                    bbox = Some(bbox.map_or(run_box, |so_far| so_far.union(run_box)));
                }
                runs.push(LabelRun {
                    face: face.clone(),
                    text,
                    // Preserve the requested CSS weight for bundled card headings.
                    // Registered families refer to the specific measured design.
                    weight: if spec.is_node
                        && inherited == Some(FontWeight::Number(600))
                        && face.css_variable().is_none()
                    {
                        FontWeight::Number(600)
                    } else {
                        face.weight()
                    },
                    style: face.style(),
                    x,
                    width: run_width,
                    format,
                    size: (format.script != Script::Baseline).then_some(size),
                    rise,
                    code: is_code(face),
                    lead: lead.cloned(),
                });
                x += run_width;
            }
            placed_lines.push(LabelLine {
                runs,
                width: width_sum,
                baseline,
            });
        }
        (placed_lines, bbox.unwrap_or_default())
    };
    let background = if spec.add_background && !spec.text.is_empty() {
        // The reference measures the background before the label style is applied to the text,
        // so the rectangle is the box of the unstyled text.
        let unstyled = if font_size == spec.font_size {
            bbox
        } else {
            place_bbox(&lines, spec.font_size, spec.anchor)?
        };
        Some(BBox::new(
            unstyled.x - BACKGROUND_PADDING,
            unstyled.y - BACKGROUND_PADDING,
            unstyled.width + 2.0 * BACKGROUND_PADDING,
            unstyled.height + 2.0 * BACKGROUND_PADDING,
        ))
    } else {
        None
    };
    Ok(LabelLayout {
        lines,
        bbox,
        background,
        font_size,
        title: spec.title,
        anchor: spec.anchor,
    })
}

/// The text of a word as it is drawn: after the first word of a line, with the space before it,
/// unless it continues the word before ([`GLUE`]).
fn rendered_word(text: &str, leading_space: bool) -> String {
    let text = text.strip_prefix(TEXT_SPACE).unwrap_or(text);
    if let Some(rest) = text.strip_prefix(GLUE) {
        rest.to_owned()
    } else if leading_space {
        let mut out = String::with_capacity(text.len() + 1);
        out.push(' ');
        out.push_str(text);
        out
    } else {
        text.to_owned()
    }
}

/// The text of a word as it is drawn at the start of a line: [`rendered_word`] without the space.
fn without_lead(text: &str) -> &str {
    let text = text.strip_prefix(TEXT_SPACE).unwrap_or(text);
    text.strip_prefix(GLUE).unwrap_or(text)
}

/// A word of a line that [`pack_words`] made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Packed<'a> {
    /// The word of the label line with this index.
    Word(usize),
    /// A part of the word with this index, split because the word is too wide for a line.
    Part(usize, &'a str),
}

/// Packs the words of a line into lines of at most `width`, as
/// [`ferrigura_text::split_line_to_fit_width`] does, or
/// [`ferrigura_text::split_line_keeping_words`] with `whole`, the width up to which a word that
/// is too wide stays one line. The words hold no space, so there is no joiner among them.
///
/// `advances` are the advances of the words where they stand: the first at the start of a line, any
/// other with the space before it. `starting` measures a word, or a part of one, at the start of a
/// line. The width of a line is the sum of its advances in order, so it grows with the line.
///
/// # Errors
///
/// As [`ferrigura_text::split_line_to_fit_width`], and the first error `starting` reports.
fn pack_words<'a>(
    words: &'a [LabelWord<'_>],
    width: f64,
    whole: Option<f64>,
    advances: &[f64],
    starting: &dyn Fn(usize, &str) -> Result<f64, TextError>,
) -> Result<Vec<Vec<Packed<'a>>>, TextError> {
    if words.iter().any(|word| word.text.contains('\n')) {
        return Err(TextError::NewlineInLine);
    }
    let mut lines = Vec::new();
    let mut line = Vec::new();
    let mut line_width = 0.0;
    for (index, word) in words.iter().enumerate() {
        if !line.is_empty() {
            let with_word = line_width + advances[index];
            if with_word <= width {
                line.push(Packed::Word(index));
                line_width = with_word;
                continue;
            }
            // The word starts the next line.
            lines.push(std::mem::take(&mut line));
        }
        let alone = if index == 0 {
            advances[0]
        } else {
            starting(index, &word.text)?
        };
        if alone <= width {
            line.push(Packed::Word(index));
            line_width = alone;
        } else if whole.is_some_and(|limit| alone <= limit) {
            lines.push(vec![Packed::Word(index)]);
        } else {
            let (parts, last_fits) = split_wide_word(&word.text, &mut |part| {
                line_width = starting(index, part)?;
                Ok(line_width <= width)
            })?;
            lines.extend(parts.iter().map(|part| vec![Packed::Part(index, part)]));
            if last_fits {
                // The words after it can share the line of the last part, which was measured last.
                line = lines.pop().unwrap_or_default();
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    Ok(lines)
}

/// A word of a label line: its text as it is drawn, and its style bits.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LabelWord<'a> {
    text: Cow<'a, str>,
    style: u8,
}

/// Marks a word that continues the one before it, where a style changes inside a word
/// (`ema*i*l`): no space is drawn before it. U+2060 WORD JOINER draws nothing, so a word written
/// with one in front reads the same.
const GLUE: char = '\u{2060}';

/// Marks a code word whose space before it belongs to the text before the code span, as in
/// Mermaid 13, where a code span's run holds only the span: the space is set in the text face.
/// U+2063 INVISIBLE SEPARATOR is not drawn.
const TEXT_SPACE: char = '\u{2063}';

/// The words of a line read by `label_lines`: its pieces split at the spaces. A word whose text
/// changes style is split there into words that carry [`GLUE`].
fn words_of(line: &[TextPiece]) -> Vec<LabelWord<'_>> {
    let mut words = Vec::new();
    // Whether the last word ends the text so far, so that a piece starting with text continues it.
    let mut open = false;
    // The style of the piece the last space was in.
    let mut space_style = 0;
    for piece in line {
        for (index, text) in piece.text.split(' ').enumerate() {
            if text.is_empty() {
                open = false;
                space_style = piece.style;
                continue;
            }
            // A word at the start of a piece follows a space of the piece before; any other word
            // a space of its own piece.
            if index > 0 {
                space_style = piece.style;
            }
            let text = if index == 0 && open {
                Cow::Owned(format!("{GLUE}{text}"))
            } else if piece.style & CODE != 0 && space_style & CODE == 0 && !words.is_empty() {
                Cow::Owned(format!("{TEXT_SPACE}{text}"))
            } else {
                Cow::Borrowed(text)
            };
            words.push(LabelWord {
                text,
                style: piece.style,
            });
            open = true;
        }
    }
    words
}

/// The format of a word from its style bits: a superscript wins over a subscript, as in Mermaid 13
/// (`shiftOf` in `label.ts`).
pub(crate) fn format_of(style: u8) -> TextFormat {
    TextFormat {
        script: if style & SUP != 0 {
            Script::Super
        } else if style & SUB != 0 {
            Script::Sub
        } else {
            Script::Baseline
        },
        underline: style & UNDERLINE != 0,
        strike: style & STRIKE != 0,
    }
}

/// The index of a style's face: 0 regular, 1 bold, 2 italic, 3 bold italic, and 4 to 7 the same
/// in a code span.
fn style_slot(style: u8) -> usize {
    usize::from(style & BOLD != 0)
        + 2 * usize::from(style & ITALIC != 0)
        + 4 * usize::from(style & CODE != 0)
}

/// The runs of a word as drawn: its text in its face, or, when `lead` is given and the text starts
/// with a space, that space in `lead` and the rest in the face.
fn word_runs<'t, 'f>(text: &'t str, face: &'f Face, lead: Option<&'f Face>) -> WordRuns<'t, 'f> {
    match (lead, text.strip_prefix(' ')) {
        (Some(lead), Some(rest)) => WordRuns {
            runs: [
                Run {
                    text: &text[..1],
                    face: lead,
                },
                Run { text: rest, face },
            ],
            len: 2,
        },
        _ => WordRuns {
            runs: [Run { text, face }; 2],
            len: 1,
        },
    }
}

/// The one or two runs of a word.
struct WordRuns<'t, 'f> {
    runs: [Run<'t, 'f>; 2],
    len: usize,
}

impl<'t, 'f> std::ops::Deref for WordRuns<'t, 'f> {
    type Target = [Run<'t, 'f>];
    fn deref(&self) -> &Self::Target {
        &self.runs[..self.len]
    }
}

/// The advance of a word's runs ([`word_runs`]) at `size`, each run snapped as Chromium lays it
/// out.
fn runs_advance(runs: &[Run<'_, '_>], size: f64) -> Result<f64, TextError> {
    let mut total = 0.0;
    for run in runs {
        total += layout_width(measure(run.face, run.text, size)?);
    }
    Ok(total)
}

/// Computes the exact bounding box of laid-out lines at a different `size` (such as an unstyled
/// edge-label background box) without reconstructing [`LabelLine`] runs.
fn place_bbox(lines: &[LabelLine], size: f64, anchor: Anchor) -> Result<BBox, TextError> {
    let mut bbox: Option<BBox> = None;
    let mut last_metrics: Option<(*const Face, Script, ferrigura_text::TextBox)> = None;
    for (index, line) in lines.iter().enumerate() {
        let baseline = size * (1.0 + LINE_HEIGHT * index as f64);
        let mut widths = Vec::with_capacity(line.runs.len());
        let mut width = 0.0;
        let mut blank = true;
        for run in &line.runs {
            let (run_width, ink) = measure_line_metrics(
                &word_runs(&run.text, &run.face, run.lead.as_deref()),
                run.format.size(&run.face, size)?,
            )?;
            if blank && run.text.bytes().any(|b| b != b' ') {
                blank = false;
            }
            width += run_width;
            widths.push((&run.face, run.format, run_width, ink));
        }
        let mut x = match anchor {
            Anchor::Middle => -width / 2.0,
            Anchor::Start | Anchor::Origin => 0.0,
        };
        for (face, format, run_width, ink) in widths {
            let face_ptr = std::ptr::from_ref::<Face>(face);
            let metrics = match last_metrics {
                Some((ptr, script, metrics)) if ptr == face_ptr && script == format.script => {
                    metrics
                }
                _ => {
                    let metrics = text_box(face, format.size(face, size)?)?;
                    last_metrics = Some((face_ptr, format.script, metrics));
                    metrics
                }
            };
            let run_box = BBox::new(
                x + ink.left,
                baseline - format.rise(face, size)? - metrics.ascent,
                ink.width(),
                metrics.height,
            );
            if !blank {
                bbox = Some(bbox.map_or(run_box, |so_far| so_far.union(run_box)));
            }
            x += run_width;
        }
    }
    Ok(bbox.unwrap_or_default())
}

/// The last `font-size` declaration of a style, in pixels. Only `px` is read; other units leave the
/// default size, as the bundled text has no relative size to resolve them against. A declaration
/// may carry `!important`, as `styles2String` writes every declaration (`shapes/util.ts`), and the
/// browser applies it, so the unit is read before that suffix.
fn declared_font_size(styles: &[String]) -> Option<f64> {
    styles.iter().rev().find_map(|declaration| {
        let (name, value) = declaration.split_once(':')?;
        if !name.trim().eq_ignore_ascii_case("font-size") {
            return None;
        }
        let value = value.trim();
        let value = strip_suffix_ignore_case(value, "!important").map_or(value, str::trim_end);
        let number = strip_suffix_ignore_case(value, "px")?;
        number.trim().parse::<f64>().ok()
    })
}

/// `text` without `suffix`, when it ends with it in any case (CSS keywords and units are not
/// case-sensitive).
fn strip_suffix_ignore_case<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let start = text.len().checked_sub(suffix.len())?;
    let tail = text.get(start..)?;
    tail.eq_ignore_ascii_case(suffix).then(|| &text[..start])
}

#[cfg(test)]
mod tests {
    use ferrigura_text::{Word, split_line_keeping_words};

    use super::*;

    fn spec<'a>(text: &'a str, label_type: LabelType, styles: &'a [String]) -> LabelSpec<'a> {
        LabelSpec {
            fonts: crate::fonts::FontContext::bundled(),
            text,
            label_type,
            width: 200.0,
            is_node: true,
            anchor: Anchor::Middle,
            wrap_in_style: true,
            add_background: false,
            styles,
            font_size: 16.0,
            title: false,
        }
    }

    #[test]
    fn a_label_whose_face_cannot_be_resolved_names_itself_in_the_error() {
        let registry = std::sync::Arc::new(ferrigura_text::registry::FontRegistry::new());
        let mut spec = spec("x", LabelType::Text, &[]);
        spec.fonts = crate::fonts::FontContext::new(Some(&registry), "Missing");
        let Err(RenderError::Text(TextError::Label { label, .. })) =
            layout_with(&spec, None, FontStyle::Normal, true)
        else {
            panic!("an unresolved face is a text error of the label");
        };
        assert_eq!(label, "x");
    }

    #[test]
    fn a_type_column_draws_its_emphasis_in_monospace() {
        let spec = spec("**b** _i_ ***bi***", LabelType::Markdown, &[]);
        let layout = layout_type(&spec, FontStyle::Normal).expect("lays out");
        let families: Vec<_> = layout
            .lines
            .iter()
            .flat_map(|line| line.runs.iter())
            .map(|run| run.face.family())
            .collect();
        assert_eq!(families.len(), 3);
        assert!(
            families
                .iter()
                .all(|family| *family == ferrigura_text::FontFamily::Mono)
        );
    }

    #[test]
    fn packs_the_words_of_a_line_as_the_port_of_split_text_does() {
        let fonts = crate::fonts::FontContext::bundled();
        let face = fonts.face(FontWeight::Normal, FontStyle::Normal).unwrap();
        // Advances that do not add up exactly, so that the order of the sum shows.
        let advance = |text: &str, leading: bool| -> Result<f64, TextError> {
            let units: f64 = text.chars().map(|c| f64::from(c as u32 % 7) + 0.1).sum();
            Ok(units + if leading { 0.3 } else { 0.0 })
        };
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |range: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % range
        };
        for _ in 0..3000 {
            let words: Vec<LabelWord> = (0..1 + next(6))
                .map(|_| LabelWord {
                    text: (0..1 + next(9))
                        .map(|_| {
                            ["a", "e\u{301}", "m", "W", "\u{1f44d}\u{1f3fd}"][next(5) as usize]
                        })
                        .collect::<String>()
                        .into(),
                    style: 0,
                })
                .collect();
            let width = next(400) as f64 / 10.0 - 1.0;
            let limit = (next(2) == 0).then_some(width * 1.7);
            let advances: Vec<f64> = words
                .iter()
                .enumerate()
                .map(|(index, word)| advance(&word.text, index != 0).unwrap())
                .collect();
            let packed = pack_words(&words, width, limit, &advances, &|_, text| {
                advance(text, false)
            })
            .unwrap();
            let packed: Vec<Vec<&str>> = packed
                .iter()
                .map(|line| {
                    line.iter()
                        .map(|packed| match *packed {
                            Packed::Word(index) => &*words[index].text,
                            Packed::Part(_, text) => text,
                        })
                        .collect()
                })
                .collect();
            let line_width = |line: &[Word]| -> Result<f64, TextError> {
                let mut total = 0.0;
                for (index, word) in line.iter().enumerate() {
                    total += advance(&word.text, index != 0)?;
                }
                Ok(total)
            };
            let line: Vec<Word> = words
                .iter()
                .map(|word| Word::new(&*word.text, &face))
                .collect();
            let ported = split_line_keeping_words(
                &line,
                &mut |line| Ok(line_width(line)? <= width),
                limit
                    .map(|limit| move |line: &[Word]| Ok(line_width(line)? <= limit))
                    .as_mut(),
            )
            .unwrap();
            let ported: Vec<Vec<&str>> = ported
                .iter()
                .map(|line| line.iter().map(|word| word.text.as_str()).collect())
                .collect();
            assert_eq!(packed, ported, "{width} {limit:?}");
        }
    }

    /// Mermaid 13's `label.spec.ts` input (D710): `<sub>` and `<sup>` are measured and drawn at the
    /// face's script size, off the baseline, and the run after them is back on it.
    #[test]
    fn draws_sub_and_superscripts_at_their_size_and_place() {
        let spec = spec("H<sub>2</sub>O x<sup>2</sup>", LabelType::String, &[]);
        let layout = layout(&spec).expect("lays out");
        let line = &layout.lines[0];
        let runs: Vec<(&str, Option<f64>, f64)> = line
            .runs
            .iter()
            .map(|run| (run.text.as_str(), run.size, run.rise))
            .collect();
        assert_eq!(
            runs,
            [
                ("H", None, 0.0),
                ("2", Some(11.184), -2.24),
                ("O", None, 0.0),
                (" x", None, 0.0),
                ("2", Some(11.184), 7.664),
            ]
        );
        // Measurement equals drawing: each run starts where the one before ends, and a script
        // run is as wide as its text at the script's size.
        for pair in line.runs.windows(2) {
            assert_eq!(pair[1].x, pair[0].x + pair[0].width);
        }
        let face = &line.runs[1].face;
        assert_eq!(
            line.runs[1].width,
            measure_line_metrics(&[Run { text: "2", face }], 11.184)
                .unwrap()
                .0
        );
        // The superscript reaches above the line's own box, and the box follows it.
        let plain = super::layout(&spec_with("Hx", LabelType::String)).expect("lays out");
        assert!(layout.bbox.y < plain.bbox.y);
        let svg = layout.svg("");
        assert!(
            svg.contains(r#"font-size="11.184" x=""#)
                && svg.contains(r#"" y="18.24">2</tspan>"#)
                && svg.contains(r#"" y="8.336">2</tspan>"#),
            "{svg}"
        );
        assert!(svg.contains(r#"" y="16">O</tspan>"#), "{svg}");
    }

    fn spec_with(text: &str, label_type: LabelType) -> LabelSpec<'_> {
        spec(text, label_type, &[])
    }

    /// `<u>` and `<s>` draw their lines on the words they hold; the space before a word is
    /// underlined only when the word before is too.
    #[test]
    fn draws_underline_and_strike_through_on_their_words() {
        let spec = spec(
            "a <u>b c</u> <s>d</s> <b><u>e</u></b>",
            LabelType::String,
            &[],
        );
        let layout = layout(&spec).expect("lays out");
        let plain =
            layout_inheriting(&spec_with("a b c d e", LabelType::String), None).expect("lays out");
        let widths = |layout: &LabelLayout| -> Vec<f64> {
            layout.lines[0].runs.iter().map(|run| run.width).collect()
        };
        assert_eq!(widths(&layout)[..4], widths(&plain)[..4]);
        let svg = layout.svg("");
        assert!(
            svg.contains(r#"> <tspan text-decoration="underline">b</tspan></tspan>"#),
            "{svg}"
        );
        assert!(
            svg.contains(r#" text-decoration="underline"> c</tspan>"#),
            "{svg}"
        );
        assert!(
            svg.contains(r#"> <tspan text-decoration="line-through">d</tspan></tspan>"#),
            "{svg}"
        );
        assert!(
            svg.contains(r#"font-weight="bold" x=""#) && svg.contains("underline\">e</tspan>"),
            "{svg}"
        );
        // Only the `<text>` and its line carry a `y`: no run leaves the baseline.
        assert_eq!(svg.matches(" y=\"").count(), 2, "{svg}");
    }

    /// A code span is drawn in the default mono design marked as code, which names its family by
    /// a variable, and the space before it, which belongs to the text, in the text face.
    #[test]
    fn draws_a_code_span_in_the_monospace_family() {
        let spec = spec("a `b c` **`d`**", LabelType::Markdown, &[]);
        let layout = layout(&spec).expect("lays out");
        let runs: Vec<(&str, bool, bool, Option<bool>)> = layout.lines[0]
            .runs
            .iter()
            .map(|run| {
                (
                    run.text.as_str(),
                    run.code,
                    run.face.is_code(),
                    run.lead.as_ref().map(|lead| lead.is_code()),
                )
            })
            .collect();
        assert_eq!(
            runs,
            [
                ("a", false, false, None),
                (" b", true, true, Some(false)),
                (" c", true, true, None),
                (" d", true, true, Some(false)),
            ]
        );
        let bold = &layout.lines[0].runs[3];
        assert_eq!(bold.face.weight(), FontWeight::Bold);
        assert_eq!(bold.lead.as_ref().unwrap().weight(), FontWeight::Bold);
        // The space before `b` is as wide as a space of the text face, and the run is the sum.
        let text_face = &layout.lines[0].runs[0].face;
        let space = layout_width(measure(text_face, " ", 16.0).unwrap());
        let code = layout_width(measure(&layout.lines[0].runs[1].face, "b", 16.0).unwrap());
        assert_eq!(layout.lines[0].runs[1].width, space + code);
        let svg = layout.svg("");
        assert!(
            svg.contains(r#"> <tspan style="font-family:var(--fg-code)">b</tspan></tspan>"#),
            "{svg}"
        );
        assert!(
            svg.contains(r#" style="font-family:var(--fg-code)" x=""#),
            "{svg}"
        );
        // The text names no family: its runs in the text face take the diagram's.
        assert!(
            svg.contains(r#"<text y="-10.1" text-anchor="start" style="">"#),
            "{svg}"
        );
        // Both subsets: the space in the text face, the span in the mono design.
        let embedded: Vec<(&str, bool)> = layout
            .text_runs()
            .iter()
            .map(|run| (run.text, run.face.is_code()))
            .collect();
        assert_eq!(
            embedded,
            [
                ("a", false),
                (" ", false),
                ("b", true),
                (" c", true),
                (" ", false),
                ("d", true)
            ]
        );
    }

    /// A plain label reads no code span, and its backticks are text.
    #[test]
    fn a_plain_label_draws_backticks_as_written() {
        let layout = layout(&spec("a `b`", LabelType::String, &[])).expect("lays out");
        assert!(layout.lines[0].runs.iter().all(|run| !run.code));
    }

    /// The text of a label as the SVG shows it: the words of all lines, one after the other, as
    /// `textContent` reads them.
    fn text_content(layout: &LabelLayout) -> String {
        layout
            .lines
            .iter()
            .flat_map(|line| line.runs.iter())
            .map(|run| run.text.as_str())
            .collect()
    }

    /// `createText` in `createText.spec.ts`: decodes HTML entities in the text. The `useHtmlLabels`
    /// variants of the spec are not ported, since HTML labels are out of scope (decision 0009).
    #[test]
    fn decodes_html_entities_in_text_when_use_html_labels_is_false_and_markdown_is_true() {
        let styles = [];
        let layout = layout(&spec(
            "5 &gt; 3 &amp;&amp; 2 &lt; 4",
            LabelType::Markdown,
            &styles,
        ))
        .expect("the label lays out");
        assert_eq!(text_content(&layout), "5 > 3 && 2 < 4");
    }

    #[test]
    fn decodes_html_entities_in_text_when_use_html_labels_is_false_and_markdown_is_false() {
        let styles = [];
        let layout = layout(&spec(
            "5 &gt; 3 &amp;&amp; 2 &lt; 4",
            LabelType::Text,
            &styles,
        ))
        .expect("the label lays out");
        assert_eq!(text_content(&layout), "5 > 3 && 2 < 4");
    }

    #[test]
    fn a_label_is_centered_and_each_run_starts_where_the_last_ends() {
        let styles = [];
        let layout = layout(&spec("**a** b", LabelType::Markdown, &styles)).expect("lays out");
        let line = &layout.lines[0];
        assert_eq!(line.runs.len(), 2);
        assert!((line.runs[0].x + line.width / 2.0).abs() < 1e-9);
        assert!((line.runs[1].x - (line.runs[0].x + line.runs[0].width)).abs() < 1e-9);
        assert_eq!(line.runs[1].text, " b");
    }

    #[test]
    fn the_svg_writes_each_line_and_word_at_an_explicit_x() {
        let styles = [];
        let layout = layout(&spec("a<br/>**b**", LabelType::Markdown, &styles)).expect("lays out");
        let svg = layout.svg("fill: red;");
        assert!(svg.starts_with(
            "<g><rect class=\"background\" style=\"stroke: none\"></rect><text y=\"-10.1\" text-anchor=\"start\" style=\"fill: red;\">"
        ));
        assert_eq!(
            svg.matches("<tspan class=\"text-outer-tspan row\"").count(),
            2
        );
        assert_eq!(svg.matches("class=\"text-inner-tspan\"").count(), 2);
        assert!(svg.contains("font-weight=\"bold\" x=\""), "{svg}");
        assert!(svg.ends_with("</text></g>"), "{svg}");
    }

    #[test]
    fn a_start_anchored_label_starts_each_line_at_zero() {
        let styles = [];
        let mut label = spec("Title<br/>second line", LabelType::Text, &styles);
        label.anchor = Anchor::Start;
        let layout = layout(&label).expect("lays out");
        for line in &layout.lines {
            assert_eq!(line.runs[0].x, 0.0);
        }
        assert_eq!(layout.bbox.x, 0.0);
        assert!(
            layout
                .svg("")
                .contains("<tspan class=\"text-outer-tspan row\" x=\"0\"")
        );
    }

    #[test]
    fn the_svg_escapes_the_text_of_a_word() {
        let styles = [];
        let layout = layout(&spec("a &lt; b", LabelType::Text, &styles)).expect("lays out");
        // The second word is drawn with its leading space, and its `<` is written as `&lt;`.
        assert!(
            layout.svg("").contains(" &lt;</tspan>"),
            "{}",
            layout.svg("")
        );
    }

    #[test]
    fn a_font_size_style_sets_the_text_and_leaves_the_background_at_the_default_size() {
        let styles = ["font-size:20px".to_owned()];
        let mut label = spec("Edge label", LabelType::Text, &styles);
        label.is_node = false;
        label.add_background = true;
        let layout = layout(&label).expect("lays out");
        assert_eq!(layout.font_size, 20.0);
        let background = layout.background.expect("the edge label has a background");
        let plain = layout_with_default(&label);
        assert_eq!(background, plain.background.expect("default has one too"));
        assert_ne!(background.height, layout.bbox.height);
    }

    /// The words of each line, as the SVG shows them, one string per line.
    fn line_texts(layout: &LabelLayout) -> Vec<String> {
        layout
            .lines
            .iter()
            .map(|line| line.runs.iter().map(|run| run.text.as_str()).collect())
            .collect()
    }

    /// `styles2String` writes every declaration with `!important` (`shapes/util.ts`), and a class's
    /// `font-size` reaches the label that way (`classDef larger font-size:30px`). The size is read
    /// before the suffix, so the text is measured at 30 px.
    #[test]
    fn a_font_size_declared_with_important_sets_the_text_size() {
        let styles = ["font-size:30px !important".to_owned()];
        let layout = layout(&spec("I am a circle", LabelType::Text, &styles)).expect("lays out");
        assert_eq!(layout.font_size, 30.0);
        assert_eq!(
            declared_font_size(&["font-size: 2PX!IMPORTANT".to_owned()]),
            Some(2.0)
        );
        assert_eq!(
            declared_font_size(&["font-size:2em !important".to_owned()]),
            None
        );
    }

    /// A node label is wrapped inside the group that carries its style, so the wrap measures the
    /// text at the class's size (`createText.ts` `computeWidthOfText` in `.label`): "I am a circle"
    /// is one line at 16 px and two at 30 px, as the reference draws `Node4` in `65-3-bigger-font`.
    #[test]
    fn a_node_label_wraps_at_the_font_size_its_class_declares() {
        let unstyled = {
            let mut label = spec("I am a circle", LabelType::Text, &[]);
            label.width = 120.0;
            layout(&label).expect("lays out")
        };
        assert_eq!(line_texts(&unstyled), vec!["I am a circle".to_owned()]);

        let styles = ["font-size:30px !important".to_owned()];
        let mut label = spec("I am a circle", LabelType::Text, &styles);
        label.width = 120.0;
        let styled = layout(&label).expect("lays out");
        assert_eq!(
            line_texts(&styled),
            vec!["I am a".to_owned(), "circle".to_owned()]
        );
    }

    fn layout_with_default(label: &LabelSpec<'_>) -> LabelLayout {
        let mut plain = label.clone();
        plain.styles = &[];
        layout(&plain).expect("lays out")
    }

    /// Whole words stay unbroken up to `WHOLE_WORD_LIMIT`, wrap between words normally, and break
    /// when a single word exceeds the bound.
    #[test]
    fn keeps_a_word_whole_up_to_the_bound() {
        let styles = [];
        let mut label = spec(
            "Send ConfirmationNotification now",
            LabelType::Text,
            &styles,
        );
        label.width = 150.0;
        let broken = line_texts(&layout(&label).expect("lays out"));
        assert_eq!(broken, ["Send", "ConfirmationNotifica", "tion now"]);
        let whole = layout_keeping_words(&label).expect("lays out");
        assert_eq!(
            line_texts(&whole),
            ["Send", "ConfirmationNotification", "now"]
        );
        // A line wider than the wrapping width, and the box is that line's.
        assert!(whole.lines[1].width > label.width);
        assert!((whole.bbox.width - whole.lines[1].width).abs() < 2.0);

        let url = "x".repeat(200);
        label.text = &url;
        let lines = line_texts(&layout_keeping_words(&label).expect("lays out"));
        assert!(lines.len() > 1, "a word past the bound still breaks");
        assert_eq!(lines, line_texts(&layout(&label).expect("lays out")));
    }

    #[test]
    fn matching_background_font_size_reuses_bbox_and_infinity_width_skips_wrapping() {
        let styles = [];
        let mut label = spec("Alpha Beta Gamma", LabelType::Text, &styles);
        label.add_background = true;
        label.width = f64::INFINITY;
        let laid_out = layout(&label).expect("lays out");
        let bg = laid_out.background.expect("background present");
        assert_eq!(bg.x, laid_out.bbox.x - BACKGROUND_PADDING);
        assert_eq!(bg.y, laid_out.bbox.y - BACKGROUND_PADDING);
        assert_eq!(bg.width, laid_out.bbox.width + 2.0 * BACKGROUND_PADDING);
        assert_eq!(bg.height, laid_out.bbox.height + 2.0 * BACKGROUND_PADDING);
        assert_eq!(line_texts(&laid_out), vec!["Alpha Beta Gamma".to_owned()]);
    }

    #[test]
    fn registered_label_runs_share_resolved_face_arc() {
        use ferrigura_text::{FontFamily, FontRegistry, face};
        use std::sync::Arc;

        let mut registry = FontRegistry::new();
        let data = face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal)
            .data()
            .to_vec();
        registry
            .register("SharedSans", data, FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        let registry = Arc::new(registry);
        let styles = [];
        let mut label = spec("One Two Three", LabelType::Text, &styles);
        label.fonts = crate::fonts::FontContext::new(Some(&registry), "SharedSans");
        let laid_out = layout(&label).expect("lays out");
        let runs = &laid_out.lines[0].runs;
        assert_eq!(runs.len(), 3);
        assert!(std::ptr::eq(&*runs[0].face, &*runs[1].face));
        assert!(std::ptr::eq(&*runs[1].face, &*runs[2].face));
    }
}
