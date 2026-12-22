//! How a run of text is set beside its face: its place on the line (sub- and superscript) and the
//! lines drawn with it (underline and strike-through).
//!
//! A sub- or superscript run is measured and drawn at a smaller size and with its baseline moved,
//! both taken from the face's own `OS/2` table (`ySubscriptYSize`, `ySubscriptYOffset`,
//! `ySuperscriptYSize`, `ySuperscriptYOffset`). A face without usable values takes Mermaid 13's:
//! the size divided by 1.2 (CSS `smaller`), 0.3 em down and 0.4 em up (`label.ts`, D710). The line
//! keeps its height. Underline and strike-through change neither the advance nor the line box: a
//! viewer draws them from the face's `post` and `OS/2` tables, which the embedded subsets keep.

use crate::error::TextError;
use crate::fonts::Face;

/// Where a run sits on its line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Script {
    /// On the line's baseline, at the line's size.
    #[default]
    Baseline,
    /// Smaller and below the baseline (`<sub>`).
    Sub,
    /// Smaller and above the baseline (`<sup>`).
    Super,
}

/// The format of a run beyond its face.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TextFormat {
    /// Where the run sits on its line.
    pub script: Script,
    /// Whether a line is drawn under the run.
    pub underline: bool,
    /// Whether a line is drawn through the run.
    pub strike: bool,
}

/// The sub- and superscript metrics of a face, in ems of the line's size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScriptMetrics {
    /// The size of a subscript, as a fraction of the line's size.
    pub sub_scale: f64,
    /// How far a subscript's baseline lies below the line's.
    pub sub_drop: f64,
    /// The size of a superscript, as a fraction of the line's size.
    pub super_scale: f64,
    /// How far a superscript's baseline lies above the line's.
    pub super_rise: f64,
}

impl ScriptMetrics {
    /// Mermaid 13's metrics, for a face whose `OS/2` table gives none that are usable: the size
    /// divided by 1.2, 0.3 em down and 0.4 em up.
    pub const FALLBACK: Self = Self {
        sub_scale: 1.0 / 1.2,
        sub_drop: 0.3,
        super_scale: 1.0 / 1.2,
        super_rise: 0.4,
    };

    /// The metrics from a face's `OS/2` values in font units. A size outside 0.4 to 1 em or an
    /// offset outside 0 to 1 em is not usable, and that script takes [`ScriptMetrics::FALLBACK`].
    pub(crate) fn from_os2(units_per_em: f64, sub: (i16, i16), sup: (i16, i16)) -> Self {
        let usable = |(size, offset): (i16, i16)| {
            let size = f64::from(size) / units_per_em;
            let offset = f64::from(offset) / units_per_em;
            ((0.4..=1.0).contains(&size) && (0.0..=1.0).contains(&offset)).then_some((size, offset))
        };
        let fallback = Self::FALLBACK;
        let (sub_scale, sub_drop) = usable(sub).unwrap_or((fallback.sub_scale, fallback.sub_drop));
        let (super_scale, super_rise) =
            usable(sup).unwrap_or((fallback.super_scale, fallback.super_rise));
        Self {
            sub_scale,
            sub_drop,
            super_scale,
            super_rise,
        }
    }
}

/// The sub- and superscript metrics of `face`.
///
/// # Errors
///
/// Returns an error if the face cannot be parsed.
pub fn script_metrics(face: &Face) -> Result<ScriptMetrics, TextError> {
    Ok(face.meta()?.scripts)
}

impl TextFormat {
    /// Text on the baseline without lines.
    pub const PLAIN: Self = Self {
        script: Script::Baseline,
        underline: false,
        strike: false,
    };

    /// The size in pixels that a run in this format is measured and drawn at, in `face` on a line
    /// of `size` pixels, to 1/1000 px.
    ///
    /// # Errors
    ///
    /// Returns an error if the face cannot be parsed.
    pub fn size(self, face: &Face, size: f64) -> Result<f64, TextError> {
        Ok(match self.script {
            Script::Baseline => size,
            Script::Sub => thousandths(size * script_metrics(face)?.sub_scale),
            Script::Super => thousandths(size * script_metrics(face)?.super_scale),
        })
    }

    /// How far in pixels the run's baseline lies above the line's, in `face` on a line of `size`
    /// pixels, to 1/1000 px: positive for a superscript, negative for a subscript, zero on the
    /// baseline.
    ///
    /// # Errors
    ///
    /// Returns an error if the face cannot be parsed.
    pub fn rise(self, face: &Face, size: f64) -> Result<f64, TextError> {
        Ok(match self.script {
            Script::Baseline => 0.0,
            Script::Sub => -thousandths(size * script_metrics(face)?.sub_drop),
            Script::Super => thousandths(size * script_metrics(face)?.super_rise),
        })
    }

    /// The value of the run's `text-decoration`, or `None` without lines.
    #[must_use]
    pub fn decoration(self) -> Option<&'static str> {
        match (self.underline, self.strike) {
            (false, false) => None,
            (true, false) => Some("underline"),
            (false, true) => Some("line-through"),
            (true, true) => Some("underline line-through"),
        }
    }
}

/// `value` rounded to 1/1000 px, so that the SVG writes the size and shift it measured with in a
/// few digits.
fn thousandths(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_usable_os2_values_and_falls_back_per_script() {
        let metrics = ScriptMetrics::from_os2(1000.0, (699, 140), (699, 479));
        assert_eq!(metrics.sub_scale, 0.699);
        assert_eq!(metrics.sub_drop, 0.14);
        assert_eq!(metrics.super_rise, 0.479);
        let broken = ScriptMetrics::from_os2(1000.0, (0, 0), (699, -5));
        assert_eq!(broken, ScriptMetrics::FALLBACK);
        let half = ScriptMetrics::from_os2(1000.0, (2000, 140), (600, 350));
        assert_eq!(half.sub_scale, ScriptMetrics::FALLBACK.sub_scale);
        assert_eq!(half.super_scale, 0.6);
    }

    #[test]
    fn a_face_that_cannot_be_parsed_has_no_script_size_or_shift() {
        let face = crate::fonts::face(
            crate::FontFamily::Registered,
            crate::FontWeight::Normal,
            crate::FontStyle::Normal,
        );
        for script in [Script::Sub, Script::Super] {
            let format = TextFormat {
                script,
                ..TextFormat::PLAIN
            };
            assert!(format.size(face, 16.0).is_err());
            assert!(format.rise(face, 16.0).is_err());
        }
        assert_eq!(TextFormat::PLAIN.size(face, 16.0).unwrap(), 16.0);
        assert_eq!(TextFormat::PLAIN.rise(face, 16.0).unwrap(), 0.0);
    }

    #[test]
    fn names_the_decorations() {
        let mut format = TextFormat::PLAIN;
        assert_eq!(format.decoration(), None);
        format.underline = true;
        assert_eq!(format.decoration(), Some("underline"));
        format.strike = true;
        assert_eq!(format.decoration(), Some("underline line-through"));
        format.underline = false;
        assert_eq!(format.decoration(), Some("line-through"));
    }
}
