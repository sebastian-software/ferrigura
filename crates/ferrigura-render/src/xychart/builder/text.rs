//! The size of the texts of the chart: the reference's `TextDimensionCalculatorWithFont`
//! (`chartBuilder/textDimensionCalculator.ts`) over `computeDimensionOfText` (`createText.ts`).
//!
//! The reference measures each text in a hidden `text` element of the given font size, and reads the
//! box of its tspan with `getBoundingClientRect`. That box is the glyph box of the text
//! ([`ferrigura_text::measure_box`] through [`collapsed_box`]), not its advance, and its height is the
//! text box, a whole number of pixels. The box is in screen pixels: the reference divides it by the
//! scale of the SVG on the screen (`getScreenCTM`, `textDimensionCalculator.ts` 31-42). So the text
//! is laid out at its size in screen pixels, `fontSize * scale`, and the box is divided by the scale
//! again. At a scale of 1 that changes nothing.

use ferrigura_text::{FontStyle, FontWeight, text_box};

use crate::RenderError;
use crate::chart_label::ChartLabel;
use crate::common::text::collapsed_box;

/// The width and the height of a text box, in user units.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TextBox {
    pub width: f64,
    pub height: f64,
}

/// `getMaxDimension(texts, fontSize)`: the largest width and the largest height of the texts, not
/// their sum. No text gives zero. `scale` is the scale of the SVG on the screen, and `markdown`
/// says every label is Markdown ([`label`]).
///
/// # Errors
///
/// Returns an error if the default font cannot be read.
pub fn max_dimension<S: AsRef<str>>(
    fonts: &crate::fonts::FontContext,
    texts: &[S],
    font_size: f64,
    scale: f64,
    markdown: bool,
) -> Result<TextBox, RenderError> {
    let mut max = TextBox::default();
    for text in texts {
        let measured = measure(fonts, text.as_ref(), font_size, scale, markdown)?;
        max.width = max.width.max(measured.width);
        max.height = max.height.max(measured.height);
    }
    Ok(max)
}

/// The box of one text at `font_size`, measured on the screen at `scale`. An empty text has the empty
/// box, as the reference's tspan has no glyph to box. A label of several lines or styled runs
/// ([`label`]) is as wide as its widest line and as high as its lines.
///
/// # Errors
///
/// Returns an error if the default font cannot be read.
pub fn measure(
    fonts: &crate::fonts::FontContext,
    text: &str,
    font_size: f64,
    scale: f64,
    markdown: bool,
) -> Result<TextBox, RenderError> {
    if text.is_empty() {
        return Ok(TextBox::default());
    }
    let sans = fonts.face(FontWeight::Normal, FontStyle::Normal)?;
    let screen_size = font_size * scale;
    if let Some(rich) = label(fonts, text, screen_size, markdown, None)? {
        let height = text_box(&sans, screen_size)?.height + rich.extra_height();
        return Ok(TextBox {
            width: rich.width() / scale,
            height: height / scale,
        });
    }
    let extent = collapsed_box(&sans, text, laid_out_size(screen_size))?;
    let height = text_box(&sans, screen_size)?.height;
    Ok(TextBox {
        width: extent.width() / scale,
        height: height / scale,
    })
}

/// A label as Mermaid 13 reads an XY chart's labels (D385, #1368), when it is not one line of
/// plain text: a text written as a quoted markdown string (backticks at both ends and none
/// within, which only a quoted text can hold) is Markdown without its backticks, a number is
/// plain in every mode, and any other text is Markdown when `markdown` (`markdownAlwaysOn`) is
/// set. `weight` is the weight of the element the text sits in.
///
/// # Errors
///
/// Returns an error if a face cannot be read.
pub(crate) fn label(
    fonts: &crate::fonts::FontContext,
    text: &str,
    font_size: f64,
    markdown: bool,
    weight: Option<FontWeight>,
) -> Result<Option<ChartLabel>, RenderError> {
    if is_number(text) {
        return Ok(None);
    }
    let marked = text.len() >= 2
        && text.starts_with('`')
        && text.ends_with('`')
        && !text[1..text.len() - 1].contains('`');
    let written = if marked {
        &text[1..text.len() - 1]
    } else {
        text
    };
    let label = ChartLabel::read(
        fonts,
        written,
        font_size,
        marked || markdown,
        weight,
        FontStyle::Normal,
    )?;
    Ok((!label.is_plain()).then_some(label))
}

/// `/^[-+]?(?:\d+(?:\.\d*)?|\.\d+)$/`: a number, which is a value and never Markdown.
fn is_number(text: &str) -> bool {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (whole, fraction) = match digits.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (digits, None),
    };
    let all_digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    match fraction {
        None => !whole.is_empty() && all_digits(whole),
        Some(fraction) => {
            all_digits(whole) && all_digits(fraction) && (!whole.is_empty() || !fraction.is_empty())
        }
    }
}

/// The size Chromium lays text out at: floored to 1/100 px (`common::text`, `laid_out_size`).
fn laid_out_size(size: f64) -> f64 {
    ((size * 100.0) + 1e-6).floor() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_a_scale_of_one_the_box_is_the_text_box() {
        // A probe of the reference: `Sales Revenue` at 14 px is 89.734375 wide, and its
        // box is 17 px high. The height is a whole number of pixels.
        let text = measure(
            &crate::fonts::FontContext::bundled(),
            "Sales Revenue",
            14.0,
            1.0,
            false,
        )
        .expect("the font reads");
        assert_eq!(text.height, 17.0);
        assert_eq!(text.width, 89.734375);
    }

    #[test]
    fn a_scaled_svg_measures_the_text_on_the_screen_and_divides_back() {
        // Measured at 6 px (20 px at 0.3) the box is 8 screen pixels: 8 / 0.3 user units.
        let text = measure(
            &crate::fonts::FontContext::bundled(),
            "Wide chart scaled down to fit",
            20.0,
            0.3,
            false,
        )
        .expect("the font reads");
        assert_eq!(text.height, 8.0 / 0.3);
        assert_eq!(text.width, 255.10416666666669);
    }

    #[test]
    fn an_empty_text_has_no_box() {
        assert_eq!(
            measure(&crate::fonts::FontContext::bundled(), "", 14.0, 1.0, false)
                .expect("the font reads"),
            TextBox::default()
        );
    }

    #[test]
    fn a_label_of_two_lines_is_as_high_as_its_lines() {
        let fonts = crate::fonts::FontContext::bundled();
        let one = measure(&fonts, "Sales", 14.0, 1.0, false).expect("the font reads");
        let two = measure(&fonts, "Sales\\nRevenue", 14.0, 1.0, false).expect("the font reads");
        let pitch = label(&fonts, "Sales\\nRevenue", 14.0, false, None)
            .expect("the font reads")
            .expect("two lines")
            .pitch();
        assert_eq!(two.height, one.height + pitch);
    }

    #[test]
    fn a_quoted_markdown_string_is_markdown_and_a_number_is_plain() {
        let fonts = crate::fonts::FontContext::bundled();
        assert!(
            label(&fonts, "`**Q1**`", 14.0, false, None)
                .expect("the font reads")
                .is_some()
        );
        assert!(
            label(&fonts, "**Q1**", 14.0, false, None)
                .expect("the font reads")
                .is_none()
        );
        assert!(
            label(&fonts, "**Q1**", 14.0, true, None)
                .expect("the font reads")
                .is_some()
        );
        for number in ["1.", "-2.5", ".5", "+3"] {
            assert!(is_number(number), "{number}");
        }
        for text in [".", "1.2.3", "a1", ""] {
            assert!(!is_number(text), "{text}");
        }
    }
}
