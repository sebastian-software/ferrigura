//! The horizontal box `getBBox` gives a line of SVG text.
//!
//! Chromium takes the box of a `<text>` (and of each `<tspan>`) as the union of two things for every
//! run: its advance, snapped to the layout unit ([`layout_width`]), and the outline of every glyph in
//! it. A glyph whose ink reaches past its advance widens the box: the `j` of Ferrigura Sans
//! starts 0.812 px left of its origin at 14 px, and its italic `f` ends past its advance. The box of
//! a whole line is therefore not its advance. Its vertical extent is the text box of
//! [`crate::text_box`]; the ink never changes it (probed at 10 to 18.5 px in all four styles).
//!
//! The rule is checked against Chromium in `tests/extents.rs`, on the `extents` section of
//! `tests/fixtures/chromium.json` (`tools/port/text/chromium-fixture.ts`): every printable glyph of
//! the Lexica faces in four styles, words that overhang at either end, and lines whose runs change
//! style. Chromium's canvas ink bounds give the same glyph boxes as the outlines read here.

use harfrust::font::Font;
use read_fonts::types::GlyphId;
use read_fonts::{FontData, FontRead};

use crate::error::TextError;
use crate::fonts::{Face, FaceMeta, OutlineTable};
use crate::measure::{
    GlyphInk, PlacedGlyph, Run, for_each_fallback_run, layout_width, shape_face_with_font,
};

/// The horizontal extent of a line, relative to the start of its first run: the left edge and the
/// right edge in pixels, as `getBBox` reports them (`x` and `x + width`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Extent {
    /// The left edge. Zero, or negative where a glyph's ink reaches left of its origin.
    pub left: f64,
    /// The right edge: the end of the advance, or further where a glyph's ink reaches past it.
    pub right: f64,
}

impl Extent {
    /// The width of the box, `right - left`.
    #[must_use]
    pub fn width(self) -> f64 {
        self.right - self.left
    }

    /// Widens the box by the outlines of a run that starts at `origin`, at `scale` pixels per font
    /// unit.
    fn add(&mut self, ink: &[GlyphInk], origin: f64, scale: f64) {
        for glyph in ink {
            let left = origin + glyph.x * scale + glyph.x_min * scale;
            let right = origin + glyph.x * scale + glyph.x_max * scale;
            self.left = self.left.min(left);
            self.right = self.right.max(right);
        }
    }
}

/// The box `getBBox` gives a run of text set in one face at `size` pixels, relative to the start of
/// the run. A text with no glyphs has the empty box at the origin.
///
/// # Errors
///
/// Returns an error if the font cannot be read or shaped.
pub fn measure_box(face: &Face, text: &str, size: f64) -> Result<Extent, TextError> {
    measure_line_box(&[Run { text, face }], size)
}

/// The box `getBBox` gives a line made of runs at `size` pixels: the runs follow each other, each
/// starts where the snapped advances of the runs before it end, and the box is the union of the
/// advance of every run and the ink of every glyph. This is the box of a `<text>` whose `<tspan>`s
/// carry the runs' styles, as Mermaid's styled words are. The line's own advance, the sum of the
/// snapped run advances, is its width for anchoring (`text-anchor` shifts the line by it), so the
/// box of an anchored line is this extent moved by the anchor's shift.
///
/// # Errors
///
/// Returns an error if a font cannot be read or shaped.
pub fn measure_line_box(runs: &[Run<'_, '_>], size: f64) -> Result<Extent, TextError> {
    measure_line_metrics(runs, size).map(|(_, extent)| extent)
}

/// Returns the snapped line advance and its ink-inclusive extent in one shaping pass.
/// Each run is snapped independently, just as in [`measure_line_box`].
///
/// # Errors
///
/// Returns an error if a font cannot be read or shaped.
pub fn measure_line_metrics(runs: &[Run<'_, '_>], size: f64) -> Result<(f64, Extent), TextError> {
    let mut extent = Extent::default();
    let mut start = 0.0_f64;
    for run in runs {
        // A run is one `tspan` and is snapped once, as a whole, whatever faces its characters fall
        // back to (`fallback_runs`): the stretches' advances are summed unsnapped, and the glyphs of
        // a later stretch start where the earlier ones end.
        let mut offset = 0.0_f64;
        for_each_fallback_run(*run, |stretch| {
            let (font, meta) = stretch.face.font_and_meta()?;
            let units_per_em = f64::from(font.units_per_em());
            let shaped = shape_face_with_font(stretch.face, font, stretch.text)?;
            let scale = size / units_per_em;
            let origin = start + offset;
            if EDGE_SCALES.contains(&scale) && origin.abs() <= scale * MAX_EDGE_UNITS {
                let edges = match shaped.edges.get() {
                    Some(edges) => edges,
                    None => {
                        let ink = read_ink(meta, font, stretch.face, &shaped.glyphs)?;
                        shaped.edges.get_or_init(|| edge_outlines(&ink))
                    }
                };
                extent.add(edges, origin, scale);
            } else {
                let ink = read_ink(meta, font, stretch.face, &shaped.glyphs)?;
                extent.add(&ink, origin, scale);
            }
            offset += shaped.advance * size / units_per_em;
            Ok(())
        })?;
        let advance = layout_width(offset);
        extent.right = extent.right.max(start + advance);
        start += advance;
    }
    Ok((start, extent))
}

/// The scales, in pixels per font unit, and the largest distance from the start of the line and
/// in the run, in font units, for which [`edge_outlines`] bounds a run.
const EDGE_SCALES: std::ops::Range<f64> = 1e-9..1e9;
const MAX_EDGE_UNITS: f64 = 1e11;

/// The outlines of a run that can be its leftmost or its rightmost one at some size, in order.
///
/// The box adds the start of the run, the origin and the bound of each glyph in pixels, and every
/// sum rounds, so two outlines whose edges are close can swap places. Within [`EDGE_SCALES`] and
/// [`MAX_EDGE_UNITS`] the rounding stays under 1/1000 of a font unit: an outline whose edge lies a
/// whole unit inside another's never bounds the box.
fn edge_outlines(ink: &[GlyphInk]) -> Box<[GlyphInk]> {
    let left = |glyph: &GlyphInk| glyph.x + glyph.x_min;
    let right = |glyph: &GlyphInk| glyph.x + glyph.x_max;
    let far = |units: f64| units.abs() > MAX_EDGE_UNITS;
    if ink
        .iter()
        .any(|glyph| far(glyph.x) || far(glyph.x_min) || far(glyph.x_max))
    {
        return ink.into();
    }
    let leftmost = ink.iter().map(left).fold(f64::INFINITY, f64::min);
    let rightmost = ink.iter().map(right).fold(f64::NEG_INFINITY, f64::max);
    ink.iter()
        .filter(|glyph| left(glyph) < leftmost + 1.0 || right(glyph) > rightmost - 1.0)
        .copied()
        .collect()
}

/// The outlines of the glyphs of a run shaped in `face`, without the glyphs that have none.
fn read_ink(
    meta: &FaceMeta,
    font: &Font,
    face: &Face,
    glyphs: &[PlacedGlyph],
) -> Result<Vec<GlyphInk>, TextError> {
    if glyphs.is_empty() {
        return Ok(Vec::new());
    }
    let outlines = Outlines::of(meta, font, face.data())?;
    let mut ink = Vec::with_capacity(glyphs.len());
    for placed in glyphs {
        if let Some((x_min, x_max)) = outlines.bounds(placed.glyph)? {
            ink.push(GlyphInk {
                x: placed.x,
                x_min,
                x_max,
            });
        }
    }
    Ok(ink)
}

/// Only the default TrueType instance can use the bounds stored in glyf.
enum Outlines<'a> {
    TrueType {
        loca: read_fonts::tables::loca::Loca<'a>,
        glyf: read_fonts::tables::glyf::Glyf<'a>,
    },
    Metrics(read_fonts::model::metrics::GlyphMetrics<'a>),
}

impl<'a> Outlines<'a> {
    fn of(meta: &FaceMeta, font: &'a Font, data: &'a [u8]) -> Result<Self, TextError> {
        match &meta.outlines {
            OutlineTable::TrueType {
                loca_range,
                glyf_range,
                is_long,
            } => {
                let loca = read_fonts::tables::loca::Loca::read_with_args(
                    FontData::new(&data[loca_range.clone()]),
                    *is_long,
                )
                .map_err(|_| TextError::InvalidFont)?;
                let glyf =
                    read_fonts::tables::glyf::Glyf::read(FontData::new(&data[glyf_range.clone()]))
                        .map_err(|_| TextError::InvalidFont)?;
                Ok(Self::TrueType { loca, glyf })
            }
            OutlineTable::Metrics => Ok(Self::Metrics(font.glyph_metrics())),
            OutlineTable::Invalid => Err(TextError::InvalidFont),
        }
    }

    /// Horizontal bounds in font units, or None for an empty outline.
    fn bounds(&self, glyph: u32) -> Result<Option<(f64, f64)>, TextError> {
        match self {
            Self::TrueType { loca, glyf } => {
                let outline = loca
                    .get_glyf(GlyphId::new(glyph), glyf)
                    .map_err(|_| TextError::InvalidFont)?;
                Ok(outline.map(|outline| (f64::from(outline.x_min()), f64::from(outline.x_max()))))
            }
            Self::Metrics(metrics) => {
                let bounds = metrics
                    .extents_exact(GlyphId::new(glyph))
                    .ok_or(TextError::InvalidFont)?;
                let left = bounds.x_bearing.to_f64();
                Ok(Some((left, left + bounds.width.to_f64())))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_ink_bounds_use_the_selected_outline_at_every_scale() {
        use crate::{
            FontFamily, FontStyle, FontWeight, defaults::fixture_face, measure::render_scope,
        };
        let run = |weight| Run {
            face: fixture_face(
                FontFamily::Sans,
                FontWeight::Number(weight),
                FontStyle::Italic,
            ),
            text: "jf",
        };
        let left = |weight, size| measure_line_metrics(&[run(weight)], size).unwrap().1.left / size;
        render_scope(|| {
            let at_575 = left(575, 32.);
            assert_ne!(at_575, left(400, 32.));
            assert_eq!(at_575, left(575, 16.));
            assert!((at_575 - left(575, 1e-8)).abs() < 1e-9);
        });
    }

    #[test]
    fn the_edge_outlines_of_a_run_give_the_box_of_all_its_outlines() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |range: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % range) as f64
        };
        for round in 0..20_000 {
            // Narrow glyphs on top of each other in every other run, so that edges come close.
            let step = if round % 2 == 0 { 700 } else { 3 };
            let mut x = 0.0;
            let ink: Vec<GlyphInk> = (0..next(12) as usize)
                .map(|_| {
                    x += next(step);
                    let x_min = next(120) - 60.0;
                    GlyphInk {
                        x,
                        x_min,
                        x_max: x_min + next(step),
                    }
                })
                .collect();
            let edges = edge_outlines(&ink);
            for (size, units_per_em) in [(16.0, 1000.0), (11.2, 2048.0), (0.013, 16.0)] {
                let origin = layout_width(next(100_000) / 7.0);
                let (mut all, mut few) = (Extent::default(), Extent::default());
                all.add(&ink, origin, size / units_per_em);
                few.add(&edges, origin, size / units_per_em);
                assert_eq!(all.left.to_bits(), few.left.to_bits(), "{ink:?}");
                assert_eq!(all.right.to_bits(), few.right.to_bits(), "{ink:?}");
            }
        }
        let far = [GlyphInk {
            x: 1e13,
            x_min: 0.0,
            x_max: 1.0,
        }; 3];
        assert_eq!(edge_outlines(&far).len(), 3);
    }
}
