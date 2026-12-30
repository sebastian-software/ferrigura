//! The labels of the charts (pie, gantt, XY chart and quadrant chart) as Mermaid 13 reads them:
//! one writer for text of several lines and styled runs.
//!
//! Mermaid 13 reads a chart's labels as it reads every label (`readLabel` and `layoutLabel` in
//! `packages/core/src/text`): a written `\n` and `<br>` break the line, the drawn tags style their
//! runs, and a quoted markdown string (or every label, with `markdownAlwaysOn`) is Markdown. Only
//! the axis and quadrant texts of a quadrant chart wrap ([`ChartLabel::read_wrapped`]). A label that
//! reads as one line of plain text stays with its chart's own one-line drawing
//! ([`ChartLabel::read`] gives `None`); any other label is laid out by the unified label
//! layout ([`crate::unified::label`]) and drawn with each run at its own `x` and baseline, as every
//! label is (decision 0010). Each chart places the block: which line keeps the place of a one-line
//! label, and how far the space around it grows.

use ferrigura_model::flowchart::LabelType;
use ferrigura_text::{FontStyle, FontWeight, Run, text_box};

use crate::RenderError;
use crate::common::shown_text;
use crate::fonts::{FontContext, FontFace};
use crate::svg::push_number;
use crate::unified::geom::Point;
use crate::unified::label::{Anchor, LabelLayout, LabelSpec, layout_in_style, write_line_runs};

/// Where the lines of a chart label are anchored on the `x` it is drawn at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextAnchor {
    /// Every line starts at `x`.
    Start,
    /// Every line is centered on `x`.
    Middle,
    /// Every line ends at `x`.
    End,
}

/// A chart label of several lines or with styled runs, read and measured.
#[derive(Debug, Clone)]
pub(crate) struct ChartLabel {
    layout: LabelLayout,
    size: f64,
    pitch: Option<f64>,
    ascent: f64,
    descent: f64,
}

impl ChartLabel {
    /// Reads `raw`, the text the chart's model holds, at `size` pixels in the label family of
    /// `fonts`. `markdown` says the label is Markdown: the parser marked it as a markdown string or
    /// the type's `markdownAlwaysOn` is on; a quoted markdown string is Markdown in any case.
    /// `weight` and `style` are those of the element the label sits in.
    ///
    /// `None` is a label of one line of plain text, as Mermaid 12 drew it: the chart draws it with
    /// its own one-line text element, and its place and measure stay the chart's.
    ///
    /// # Errors
    ///
    /// Returns an error if a face cannot be read.
    pub(crate) fn read(
        fonts: &FontContext,
        raw: &str,
        size: f64,
        markdown: bool,
        weight: Option<FontWeight>,
        style: FontStyle,
    ) -> Result<Option<Self>, RenderError> {
        Self::read_wrapped(fonts, raw, size, markdown, weight, style, f64::INFINITY)
    }

    /// [`Self::read`] for a label that wraps at `width` pixels. A word wider than that breaks
    /// between two characters, since a chart does not grow with its labels.
    ///
    /// # Errors
    ///
    /// As [`Self::read`].
    pub(crate) fn read_wrapped(
        fonts: &FontContext,
        raw: &str,
        size: f64,
        markdown: bool,
        weight: Option<FontWeight>,
        style: FontStyle,
        width: f64,
    ) -> Result<Option<Self>, RenderError> {
        // The face of a plain run: the inherited weight resolves to a face of its own weight.
        let face = fonts.face(weight.unwrap_or(FontWeight::Normal), style)?;
        // A supplied font can fail to measure the label, which is an error of the label. At a size
        // that is not a number, the label breaks into lines.
        if matches!(face, FontFace::Bundled(_))
            && !size.is_nan()
            && width == f64::INFINITY
            && has_no_markup(raw)
        {
            return Ok(None);
        }
        let coded = ferrigura_syntax::label::decode_codes(raw);
        // `label_source` keeps a quoted markdown string's wrapper when the label is already
        // Markdown, so the wrapper is taken off first.
        let source = ferrigura_syntax::label::label_source(&coded, false, markdown);
        let is_markdown = source.markup == ferrigura_syntax::label::LabelMarkup::Markdown;
        let spec = LabelSpec {
            fonts: fonts.clone(),
            text: &source.text,
            label_type: if is_markdown {
                LabelType::Markdown
            } else {
                LabelType::String
            },
            width,
            is_node: false,
            anchor: Anchor::Start,
            wrap_in_style: false,
            add_background: false,
            styles: &[],
            font_size: size,
            title: false,
        };
        let layout = layout_in_style(&spec, weight, style)?;
        let plain = match layout.lines.as_slice() {
            [] => true,
            [line] => {
                let unstyled = line.runs.iter().all(|run| {
                    run.format == ferrigura_text::TextFormat::PLAIN
                        && run.lead.is_none()
                        && !run.code
                        && run.weight == face.weight()
                        && run.style == face.style()
                });
                let drawn: String = line.runs.iter().map(|run| run.text.as_str()).collect();
                unstyled && drawn == collapsed(&shown_text(&coded))
            }
            _ => false,
        };
        if plain {
            return Ok(None);
        }
        let metrics = text_box(&face, size)?;
        Ok(Some(Self {
            layout,
            size,
            pitch: None,
            ascent: metrics.ascent,
            descent: metrics.height - metrics.ascent,
        }))
    }

    /// The number of lines.
    pub(crate) fn line_count(&self) -> usize {
        self.layout.lines.len().max(1)
    }

    /// Sets the distance between two baselines, for a chart whose lines keep a pitch of their own.
    pub(crate) fn set_pitch(&mut self, pitch: f64) {
        let Some(first) = self.layout.lines.first().map(|line| line.baseline) else {
            return;
        };
        for (index, line) in self.layout.lines.iter_mut().enumerate() {
            line.baseline = first + index as f64 * pitch;
        }
        self.pitch = Some(pitch);
    }

    /// The distance between two baselines.
    pub(crate) fn pitch(&self) -> f64 {
        match (self.pitch, self.layout.lines.as_slice()) {
            (Some(pitch), _) => pitch,
            (None, [first, second, ..]) => second.baseline - first.baseline,
            (None, _) => self.size * 1.1,
        }
    }

    /// The height the lines add to a one-line label: one [`Self::pitch`] for each line after
    /// the first.
    pub(crate) fn extra_height(&self) -> f64 {
        (self.line_count() - 1) as f64 * self.pitch()
    }

    /// The face's ascent at the label's size: the distance from the top of a line to its
    /// baseline.
    pub(crate) fn ascent(&self) -> f64 {
        self.ascent
    }

    /// The height of the block, from the top of its first line to the bottom of its last.
    pub(crate) fn height(&self) -> f64 {
        self.ascent + self.extra_height() + self.descent
    }

    /// The advance of the widest line.
    pub(crate) fn width(&self) -> f64 {
        self.layout
            .lines
            .iter()
            .map(|line| line.width)
            .fold(0.0, f64::max)
    }

    /// The upright bold face of a run, if the label has one. A chart's emphasized text
    /// (`font-weight` 600) draws in that face once the face is embedded, so the chart subsets that
    /// text in it too ([`emphasis_face`]).
    fn bold_face(&self) -> Option<&ferrigura_text::Face> {
        self.layout
            .lines
            .iter()
            .flat_map(|line| &line.runs)
            .find(|run| {
                !run.code && run.weight == FontWeight::Bold && run.style == FontStyle::Normal
            })
            .map(|run| &*run.face)
    }

    /// The runs of the label, to subset the fonts for.
    pub(crate) fn text_runs(&self) -> Vec<Run<'_, '_>> {
        self.layout.text_runs()
    }

    /// Appends the label as a `<text>` element whose first baseline is at `y` and whose lines are
    /// anchored on `x`. `attributes` (empty, or starting with a space) go on the element; they
    /// must not set its `style`, which the writer sets to start every line where it places it.
    pub(crate) fn write(
        &self,
        out: &mut String,
        anchor: TextAnchor,
        x: f64,
        y: f64,
        attributes: &str,
    ) {
        out.push_str("<text");
        out.push_str(attributes);
        // Every run carries its own `x`: a `text-anchor` from the chart's stylesheet would move
        // each of them by its own advance.
        out.push_str(r#" style="text-anchor:start">"#);
        self.write_lines(out, anchor, x, y);
        out.push_str("</text>");
    }

    /// Appends the lines of the label, a `tspan` each, for a `<text>` element the chart writes
    /// itself with `text-anchor` start: the first baseline is at `y`, the lines are anchored on
    /// `x`.
    pub(crate) fn write_lines(&self, out: &mut String, anchor: TextAnchor, x: f64, y: f64) {
        let first = self.layout.lines.first().map_or(0.0, |line| line.baseline);
        for line in &self.layout.lines {
            let shift = match anchor {
                TextAnchor::Start => 0.0,
                TextAnchor::Middle => -line.width / 2.0,
                TextAnchor::End => -line.width,
            };
            let offset = Point {
                x: x + shift,
                y: y - first,
            };
            out.push_str(r#"<tspan x=""#);
            push_number(out, line.runs.first().map_or(0.0, |run| run.x) + offset.x);
            out.push_str(r#"" y=""#);
            push_number(out, line.baseline + offset.y);
            out.push_str(r#"">"#);
            write_line_runs(out, line, Some(offset));
            out.push_str("</tspan>");
        }
    }
}

/// The upright bold face that `labels` embed, if any. Text a chart draws at `font-weight` 600 in
/// the default faces takes that face once it is embedded, instead of a bolder rendering of the
/// regular one, so the chart subsets that text in it too.
pub(crate) fn emphasis_face<'a>(
    labels: &mut dyn Iterator<Item = &'a ChartLabel>,
) -> Option<&'a ferrigura_text::Face> {
    for label in labels {
        if let Some(face) = label.bold_face() {
            return Some(face);
        }
    }
    None
}

/// `text` with its white space collapsed and trimmed, as a label's line is read.
pub(crate) fn collapsed(text: &str) -> String {
    text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `text` is one line of plain text by its characters alone, in Markdown as well: letters,
/// digits, spaces and punctuation that no label markup uses. A dash at the start of a word is left
/// out, as it can start a list item. A label this turns down can still be plain.
fn has_no_markup(text: &str) -> bool {
    text.split(' ').all(|word| {
        !word.starts_with('-')
            && word.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || b"-.,:;/()[]{}+=%?!'\"$@|~^".contains(&byte)
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_without_markup_is_one_line_of_plain_text() {
        let fonts = FontContext::bundled();
        let face = fonts.face(FontWeight::Normal, FontStyle::Normal).unwrap();
        for text in [
            "Completed task",
            "1. Design (v2.0), 50% done",
            "don't: a/b-c; why?",
            "+1 !important 'quoted'",
            "( : ; . , / ? % )",
            " Active   task ",
            "Revenue (in $$)",
            "\"quoted\" [a] {b} c=d|e@f~g^h",
            "",
            "  ",
        ] {
            assert!(has_no_markup(text), "{text}");
            for label_type in [LabelType::String, LabelType::Markdown] {
                let spec = LabelSpec {
                    fonts: fonts.clone(),
                    text,
                    label_type,
                    width: f64::INFINITY,
                    is_node: false,
                    anchor: Anchor::Start,
                    wrap_in_style: false,
                    add_background: false,
                    styles: &[],
                    font_size: 16.0,
                    title: false,
                };
                let layout = layout_in_style(&spec, None, FontStyle::Normal).unwrap();
                assert_eq!(layout.lines.len(), 1, "{text}");
                let line = &layout.lines[0];
                let drawn: String = line.runs.iter().map(|run| run.text.as_str()).collect();
                assert_eq!(drawn, collapsed(text));
                assert!(line.runs.iter().all(|run| {
                    run.face == face
                        && run.format == ferrigura_text::TextFormat::PLAIN
                        && run.lead.is_none()
                        && !run.code
                }));
            }
        }
        for text in [
            "- item", "* item", " - item", "_a_", "a\\nb", "a<br>b", "`a`", "#amp;", "&amp;",
            "a\tb", "a\nb", "ä",
        ] {
            assert!(!has_no_markup(text), "{text}");
        }
    }

    #[test]
    fn a_label_at_a_size_that_is_not_a_number_breaks_into_lines() {
        let read = |size| {
            let fonts = FontContext::bundled();
            ChartLabel::read(&fonts, "Sales", size, false, None, FontStyle::Normal).unwrap()
        };
        assert!(read(16.0).is_none());
        assert_eq!(read(f64::NAN).unwrap().layout.lines.len(), 5);
    }
}
