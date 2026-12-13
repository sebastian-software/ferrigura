//! Errors of measuring, wrapping and embedding text.

use std::fmt;

/// An error from measuring, shaping or subsetting text.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextError {
    /// The font data does not parse as a font.
    InvalidFont,
    /// A font registration or resolution failed.
    Registration(String),
    /// A selected face shaped part of a visible grapheme to a missing glyph.
    MissingGlyph {
        /// The grapheme containing the missing glyph.
        sequence: String,
        /// The requested family list.
        family: String,
        /// The UTF-8 byte offset in the supplied text, not a source-document position.
        byte_offset: usize,
    },
    /// The font has no line metrics, so no text box can be derived from it.
    MissingLineMetrics,
    /// The shaper rejected the text. The message is for diagnostics.
    Shape(String),
    /// Subsetting the font failed; the message comes from `skera`.
    Subset(String),
    /// A word holds a newline, so the line cannot be wrapped; the reference throws for it.
    NewlineInLine,
    /// Measurement of a diagram label failed.
    Label {
        /// Label text before Markdown processing.
        label: String,
        /// Possible one-based line and character column from a unique text match, not a parser span.
        position: Option<(usize, usize)>,
        /// The underlying text error.
        source: Box<TextError>,
    },
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Label {
                position, source, ..
            } => {
                if let Some((line, column)) = position {
                    write!(f, "possible label at {line}:{column}: ")?;
                }
                source.fmt(f)
            }
            Self::Registration(message) => f.write_str(message),
            Self::MissingGlyph {
                sequence,
                family,
                byte_offset,
            } => {
                write!(
                    f,
                    "selected font for {family:?} cannot shape {sequence:?} ("
                )?;
                for (index, character) in sequence.chars().enumerate() {
                    if index > 0 {
                        f.write_str(" ")?;
                    }
                    write!(f, "U+{:04X}", u32::from(character))?;
                }
                write!(f, ") at text byte {byte_offset}")
            }
            Self::InvalidFont => write!(f, "the font data does not parse"),
            Self::MissingLineMetrics => write!(f, "the font has no line metrics"),
            Self::Shape(message) => write!(f, "shaping failed: {message}"),
            Self::Subset(message) => write!(f, "subsetting failed: {message}"),
            Self::NewlineInLine => write!(
                f,
                "splitLineToFitWidth does not support newlines in the line"
            ),
        }
    }
}

impl std::error::Error for TextError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Label { source, .. } => Some(source.as_ref()),
            _ => None,
        }
    }
}
