//! The texts of a JSON diagram: measured, and wrapped where they are wider than a text may be.
//!
//! A value is drawn as it is, without the markup that a label can have, and its blanks are kept.

use std::collections::HashMap;

use ferrigura_text::{
    FontStyle, FontWeight, Run, layout_width, measure, split_text_to_chars, text_box,
};

use crate::RenderError;
use crate::fonts::{FontContext, FontFace};

/// How a text is set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Setting {
    /// The CSS font weight.
    pub weight: u16,
    /// Whether the text is set in italics.
    pub italic: bool,
    /// The font size, in pixels.
    pub size: f64,
}

/// A text set in lines.
#[derive(Debug)]
pub(super) struct Text {
    /// The lines with their widths, in pixels.
    pub lines: Vec<(String, f64)>,
    /// The face that all of them are set in.
    pub face: FontFace,
    /// How they are set.
    pub setting: Setting,
    /// The distance from the top of the first line to its baseline.
    pub ascent: f64,
    /// The height of one line.
    pub line_height: f64,
}

impl Text {
    /// The width of the widest line.
    pub fn width(&self) -> f64 {
        self.lines
            .iter()
            .fold(0.0, |widest, (_, width)| widest.max(*width))
    }

    /// The height of all lines.
    pub fn height(&self) -> f64 {
        self.lines.len() as f64 * self.line_height
    }

    /// Whether the text is set in the upright regular face, which the style sheet names.
    pub fn is_plain(&self) -> bool {
        self.setting.weight == 400 && !self.setting.italic
    }

    /// Whether the text has blanks that SVG text would drop or join.
    pub fn has_blanks_to_keep(&self) -> bool {
        self.lines
            .iter()
            .any(|(line, _)| line.starts_with(' ') || line.ends_with(' ') || line.contains("  "))
    }

    /// The lines as runs of their face, to embed the font for.
    pub fn runs(&self) -> impl Iterator<Item = Run<'_, '_>> {
        self.lines.iter().map(|(text, _)| Run {
            text,
            face: &self.face,
        })
    }
}

/// Sets texts, and remembers the faces and the widths of their characters.
pub(super) struct Setter {
    fonts: FontContext,
    /// The width that a line may take.
    width: f64,
    faces: Vec<Metrics>,
}

struct Metrics {
    weight: u16,
    style: FontStyle,
    face: FontFace,
    /// The advances of the characters at a font size of 1 px.
    advances: HashMap<String, f64>,
}

impl Setter {
    pub fn new(fonts: FontContext, width: f64) -> Self {
        Self {
            fonts,
            width,
            faces: Vec::new(),
        }
    }

    /// Sets a text. Each of its lines takes more than one line when it is wider than a line may be:
    /// it ends at a blank, and a word that is wider than a whole line is broken.
    pub fn set(&mut self, text: &str, setting: Setting) -> Result<Text, RenderError> {
        let index = self.face(setting)?;
        let metrics = &mut self.faces[index];
        let size = setting.size;
        let mut lines = Vec::new();
        for text in text.split('\n') {
            let width = if text.len() <= SHORT_TEXT {
                layout_width(measure(&metrics.face, text, size)?)
            } else {
                f64::INFINITY
            };
            if width <= self.width {
                lines.push((text.to_owned(), width));
                continue;
            }
            for line in metrics.wrap(text, self.width / size)? {
                let width = layout_width(measure(&metrics.face, line, size)?);
                lines.push((line.to_owned(), width));
            }
        }
        let metrics = &self.faces[index];
        let line = text_box(&metrics.face, size)?;
        let line_height = line.height.max((size * LINE_HEIGHT).round());
        Ok(Text {
            lines,
            face: metrics.face.clone(),
            setting,
            ascent: (line_height - line.height) / 2.0 + line.ascent,
            line_height,
        })
    }

    fn face(&mut self, setting: Setting) -> Result<usize, RenderError> {
        let style = if setting.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        if let Some(index) = self
            .faces
            .iter()
            .position(|known| known.weight == setting.weight && known.style == style)
        {
            return Ok(index);
        }
        let face = self.fonts.face(FontWeight::Number(setting.weight), style)?;
        self.faces.push(Metrics {
            weight: setting.weight,
            style,
            face,
            advances: HashMap::new(),
        });
        Ok(self.faces.len() - 1)
    }
}

/// The height of a line of a wrapped text, in font sizes.
const LINE_HEIGHT: f64 = 1.35;

/// The length up to which a text is measured as a whole before it is wrapped, in bytes.
const SHORT_TEXT: usize = 512;

impl Metrics {
    fn advance(&mut self, character: &str) -> Result<f64, RenderError> {
        if let Some(advance) = self.advances.get(character) {
            return Ok(*advance);
        }
        let advance = measure(&self.face, character, 1.0)?;
        self.advances.insert(character.to_owned(), advance);
        Ok(advance)
    }

    /// The lines of a text that is at most `width` font sizes wide, by the advances of its
    /// characters. The blank where a line ends is not part of any line.
    fn wrap<'t>(&mut self, text: &'t str, width: f64) -> Result<Vec<&'t str>, RenderError> {
        let mut lines = Vec::new();
        let mut start = 0;
        let mut used = 0.0;
        // The last blank of the line, and the width up to its end.
        let mut blank: Option<(usize, f64)> = None;
        let mut at = 0;
        for character in split_text_to_chars(text) {
            let advance = self.advance(character)?;
            while used + advance > width && at > start {
                if character == " " {
                    break;
                }
                if let Some((end, before)) = blank.take() {
                    lines.push(&text[start..end]);
                    start = end + 1;
                    used -= before;
                } else {
                    lines.push(&text[start..at]);
                    start = at;
                    used = 0.0;
                }
            }
            if character == " " {
                if used + advance > width && at > start {
                    lines.push(&text[start..at]);
                    start = at + 1;
                    used = 0.0;
                    blank = None;
                    at += 1;
                    continue;
                }
                // A blank at the start of a line would end it before its first word.
                if at > start {
                    blank = Some((at, used + advance));
                }
            }
            used += advance;
            at += character.len();
        }
        lines.push(&text[start..]);
        Ok(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, width: f64) -> Vec<String> {
        let mut setter = Setter::new(FontContext::bundled(), width);
        let setting = Setting {
            weight: 400,
            italic: false,
            size: 14.0,
        };
        let set = setter.set(text, setting).unwrap();
        assert_eq!(set.height(), set.lines.len() as f64 * set.line_height);
        set.lines.into_iter().map(|(line, _)| line).collect()
    }

    #[test]
    fn a_text_wraps_at_blanks_and_inside_a_word_that_is_too_wide() {
        assert_eq!(lines("one two", 300.0), ["one two"]);
        assert_eq!(lines("one two three", 60.0), ["one two", "three"]);
        assert_eq!(lines("", 60.0), [""]);
        let word = "abcdefghijklmnopqrstuvwxyz";
        let parts = lines(word, 60.0);
        assert!(parts.len() > 2, "{parts:?}");
        assert_eq!(parts.concat(), word);
        // The narrowest line still takes a character.
        assert_eq!(lines("abc", 1.0), ["a", "b", "c"]);
        assert_eq!(lines("a b", 1.0), ["a", "b"]);
        // A line break ends a line, and each line wraps on its own.
        assert_eq!(
            lines("one\n\none two three\n", 60.0),
            ["one", "", "one two", "three", ""]
        );
    }

    #[test]
    fn blanks_stay_except_for_the_one_where_a_line_ends() {
        assert_eq!(lines(" a  b ", 300.0), [" a  b "]);
        let text = "one  two  three  four  five  six";
        let parts = lines(text, 70.0);
        assert_eq!(parts.join(" "), text);
    }

    #[test]
    fn a_long_text_wraps_as_a_short_one_does() {
        let short = "lorem ipsum dolor sit amet ".repeat(4);
        let long = "lorem ipsum dolor sit amet ".repeat(40);
        let short = lines(&short, 120.0);
        let long = lines(&long, 120.0);
        assert_eq!(short[..short.len() - 1], long[..short.len() - 1]);
        assert!(long.len() > SHORT_TEXT / 30);
    }
}
