//! The text of labels, as the reference's SVG holds it: the entity codes of the input, the line
//! breaks of section names, and the width of a run as `getBBox` reports it.

use ferrigura_text::{Face, FontStyle, FontWeight, measure_box};

use crate::RenderError;
use crate::chart_label::ChartLabel;
use crate::svg::escape_into;

/// A label's text: what the SVG writes (`xml`, with the entity references the reference's decoding
/// leaves in it) and what the DOM reads from it (`plain`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Label {
    /// The text as XML, ready to sit between the tags of an element.
    pub(crate) xml: String,
    /// The text the element holds once parsed.
    pub(crate) plain: String,
}

/// The text of a label, from the text the model holds, read as Mermaid 13 reads gantt text
/// (decisions D561 and D563 of its log, [`crate::common::shown_text`]): the codes the user typed
/// (`#name;`) and the references, typed or not, become the characters they stand for, and a name
/// that labels do not decode stays as written. The XML is the plain text escaped.
pub(crate) fn label(raw: &str) -> Label {
    let plain = crate::common::shown_text(raw);
    let mut xml = String::with_capacity(plain.len());
    escape_into(&mut xml, &plain);
    Label { xml, plain }
}

/// The pieces of a section name between its line breaks: `<br>`, `</br>`, `<br/>` and `<br />` in
/// any letter case (`common.ts:8`, `/<\/?br\s*\/?>/gi`).
pub(crate) fn line_breaks(raw: &str) -> Vec<&str> {
    let bytes = raw.as_bytes();
    let mut rows = Vec::new();
    let mut row_start = 0;
    let mut index = 0;
    while index < bytes.len() {
        if let Some(end) = line_break_at(raw, index) {
            rows.push(&raw[row_start..index]);
            index = end;
            row_start = end;
        } else {
            index += 1;
        }
    }
    rows.push(&raw[row_start..]);
    rows
}

/// The end of a line break that starts at `start`, if there is one.
fn line_break_at(raw: &str, start: usize) -> Option<usize> {
    let bytes = &raw.as_bytes()[start..];
    if !bytes.starts_with(b"<") {
        return None;
    }
    let mut index = 1;
    if bytes.get(index) == Some(&b'/') {
        index += 1;
    }
    if !bytes.get(index..index + 2)?.eq_ignore_ascii_case(b"br") {
        return None;
    }
    index += 2;
    index += bytes[index..]
        .iter()
        .take_while(|b| b.is_ascii_whitespace())
        .count();
    if bytes.get(index) == Some(&b'/') {
        index += 1;
    }
    if bytes.get(index) == Some(&b'>') {
        Some(start + index + 1)
    } else {
        None
    }
}

/// The width of a run of text in the sans face at `size` pixels, as `getBBox().width` reports it: the
/// box of the glyphs, which is the advance and the outlines where they reach past it
/// ([`measure_box`]), of the text as the browser lays it out (see [`laid_out`]).
pub(crate) fn width(sans: &Face, plain: &str, size: f64) -> Result<f64, RenderError> {
    Ok(measure_box(sans, &laid_out(plain), size)?.width())
}

/// The text as SVG lays it out with the default `white-space`: each run of spaces, tabs and line
/// breaks is one space, and the spaces at either end are dropped. A label's trailing blanks are
/// therefore not in its `getBBox`, as the reference's measurements show (`width-76.03125` for
/// `Completed task` followed by twelve blanks).
fn laid_out(plain: &str) -> std::borrow::Cow<'_, str> {
    let mut prev_space = false;
    let mut clean =
        !plain.starts_with(char::is_whitespace) && !plain.ends_with(char::is_whitespace);
    if clean {
        for character in plain.chars() {
            if character == ' ' {
                if prev_space {
                    clean = false;
                    break;
                }
                prev_space = true;
            } else if character.is_whitespace() {
                clean = false;
                break;
            } else {
                prev_space = false;
            }
        }
    }
    if clean {
        return std::borrow::Cow::Borrowed(plain);
    }
    let mut out = String::with_capacity(plain.len());
    for character in plain.chars() {
        let character = if character.is_whitespace() {
            ' '
        } else {
            character
        };
        if character == ' ' && out.ends_with(' ') {
            continue;
        }
        out.push(character);
    }
    let trimmed = out.trim_matches(' ');
    if trimmed.len() == out.len() {
        std::borrow::Cow::Owned(out)
    } else {
        std::borrow::Cow::Owned(trimmed.to_owned())
    }
}

/// A task's label when Mermaid 13 draws it on several lines or with styled runs (D803): `None`
/// for one line of plain text, which the chart draws as 12.4.1 did. A milestone's label is
/// italic, and a clickable task's label is bold in a registered family.
pub(crate) fn rich_task_label(
    fonts: &crate::fonts::FontContext,
    raw: &str,
    conf: &ferrigura_model::config::GanttDiagramConfig,
    markdown: bool,
    task: &ferrigura_model::gantt::GanttTask,
) -> Result<Option<ChartLabel>, RenderError> {
    let style = if task.milestone {
        FontStyle::Italic
    } else {
        FontStyle::Normal
    };
    let clickable = task
        .classes
        .iter()
        .flat_map(|class| class.split_whitespace())
        .any(|class| class == "clickable");
    let registered = fonts
        .face(FontWeight::Normal, FontStyle::Normal)?
        .css_reference()
        .is_some();
    let weight = (clickable && registered).then_some(FontWeight::Bold);
    let label = ChartLabel::read(fonts, raw, conf.font_size as f64, markdown, weight, style)?;
    Ok((!label.is_plain()).then_some(label))
}

/// A section's name when Mermaid 13 draws it differently from 12.4.1 (D803): with a written
/// `\n`, styled runs or Markdown. `None` for a name whose lines, between its `<br>` breaks, are
/// plain text, which the chart draws as 12.4.1 did. `</br>` breaks the line as `<br>` does.
pub(crate) fn rich_section_label(
    fonts: &crate::fonts::FontContext,
    raw: &str,
    size: f64,
    markdown: bool,
    weight: Option<FontWeight>,
) -> Result<Option<ChartLabel>, RenderError> {
    let rows = line_breaks(raw);
    let mut plain = true;
    for row in &rows {
        if !ChartLabel::read(fonts, row, size, markdown, weight, FontStyle::Normal)?.is_plain() {
            plain = false;
            break;
        }
    }
    if plain {
        return Ok(None);
    }
    let label = ChartLabel::read(
        fonts,
        &rows.join("<br>"),
        size,
        markdown,
        weight,
        FontStyle::Normal,
    )?;
    Ok(Some(label))
}

/// The weight of a section's name in the lanes: the chart's emphasis
/// ([`crate::svg::chart_emphasis`]), or the face's own weight in a registered family.
pub(crate) fn section_weight(face: &Face) -> Option<FontWeight> {
    (crate::svg::chart_emphasis(face) == "600").then_some(FontWeight::Number(600))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME_OPEN: &str = "ﬂ°";
    const NUMBER_OPEN: &str = "ﬂ°°";
    const CLOSE: &str = "¶ß";

    fn name(text: &str) -> String {
        format!("{NAME_OPEN}{text}{CLOSE}")
    }

    fn number(text: &str) -> String {
        format!("{NUMBER_OPEN}{text}{CLOSE}")
    }

    #[test]
    fn a_placeholder_is_read_as_the_character_it_names() {
        let label = label(&format!("a {} b {}", name("quot"), number("35")));
        assert_eq!(label.plain, "a \" b #");
        assert_eq!(label.xml, "a &quot; b #");
    }

    #[test]
    fn the_names_labels_decode_are_read_and_others_stay_as_written() {
        // Mermaid 13 (D561, D563): `nbsp` and `colon` are names labels decode, `bogus` is not.
        let label = label(&format!(
            "{}{}{}",
            name("nbsp"),
            name("colon"),
            name("bogus")
        ));
        assert_eq!(label.plain, "\u{a0}:#bogus;");
    }

    #[test]
    fn a_typed_reference_is_decoded() {
        let label = label("a &amp; b &lt;c&gt; &bogus;");
        assert_eq!(label.plain, "a & b <c> &bogus;");
        assert_eq!(label.xml, "a &amp; b &lt;c&gt; &amp;bogus;");
    }

    #[test]
    fn malformed_placeholder_stays_literal_without_stalling() {
        let raw = format!("pre {NAME_OPEN}broken & mid {} post", name("amp"));
        let label = label(&raw);
        assert_eq!(label.plain, "pre &broken & mid & post");
    }

    #[test]
    fn text_without_placeholders_is_escaped() {
        let label = label("a <b> & #c; \"d\"");
        assert_eq!(label.plain, "a <b> & #c; \"d\"");
        assert_eq!(label.xml, "a &lt;b&gt; &amp; #c; &quot;d&quot;");
    }

    #[test]
    fn blanks_at_the_ends_and_runs_of_blanks_are_not_laid_out() {
        assert_eq!(laid_out("Completed task            "), "Completed task");
        assert_eq!(laid_out("  a \t b  "), "a b");
        assert_eq!(laid_out("   "), "");
    }

    #[test]
    fn the_breaks_of_a_section_name_split_it() {
        assert_eq!(
            line_breaks("A<br>B<BR/>C<br />D</br>E"),
            vec!["A", "B", "C", "D", "E"]
        );
        assert_eq!(line_breaks("no breaks"), vec!["no breaks"]);
        assert_eq!(line_breaks("Ü<br>日本<br/>🦀"), vec!["Ü", "日本", "🦀"]);
        assert_eq!(line_breaks("x<bra>y"), vec!["x<bra>y"]);
    }
}
