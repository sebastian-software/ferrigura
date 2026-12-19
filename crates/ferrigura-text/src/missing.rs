//! A display font for the primary glyph used when the registered cascade has no coverage.

use base64::Engine;
use kurbo::{BezPath, CubicBez, Point};
use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, PathElement};
use read_fonts::types::{FWord, GlyphId, NameId, Tag, UfWord};
use read_fonts::{FontRef, TableProvider};
use unicode_segmentation::UnicodeSegmentation;
use write_fonts::FontBuilder;
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::{
    cmap::Cmap,
    glyf::{GlyfLocaBuilder, Glyph, SimpleGlyph},
    head::Head,
    hmtx::{Hmtx, LongMetric},
    loca::Loca,
    maxp::Maxp,
    name::{Name, NameRecord},
    post::Post,
};

use crate::measure::{Run, for_each_fallback_run, shape_face_with_font};
use crate::{Face, FontFamily, TextError};

/// The private-use character mapped to the copied `.notdef` glyph in the display font.
pub const NOTDEF_MARKER: char = '\u{e000}';

pub(crate) fn missing_glyph_candidate(character: char) -> bool {
    !character.is_control()
        && !matches!(character, '\u{200c}'..='\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

/// Finds uncovered visible characters in the same resolved cascade used for measurement.
/// Controls and default-ignorable characters that do not shape to `.notdef` are skipped.
///
/// # Errors
/// Returns the font or shaping error if checking the run fails.
pub fn missing_glyph_positions(run: Run<'_, '_>) -> Result<Vec<(usize, char)>, TextError> {
    if run.text.is_ascii() && matches!(run.face.family(), FontFamily::Sans | FontFamily::Mono) {
        return Ok(Vec::new());
    }
    let mut missing = Vec::new();
    let mut offset = 0;
    for_each_fallback_run(run, |stretch| {
        let font = stretch.face.font()?;
        let map = font.charmap();
        let uncovered = |c| missing_glyph_candidate(c) && map.map_unicode(c).is_none();
        if stretch.text.chars().any(uncovered) {
            // A character can have no cmap entry and still shape successfully as part of a
            // cluster, for example when a base and combining mark compose to a covered glyph.
            let shaped = shape_face_with_font(stretch.face, font, stretch.text)?;
            let mut zeros: Vec<_> = shaped
                .glyphs
                .iter()
                .filter(|glyph| glyph.glyph == 0)
                .map(|glyph| glyph.cluster as usize)
                .collect();
            zeros.sort_unstable();
            let mut zeros = zeros.into_iter().peekable();
            for (index, grapheme) in stretch.text.grapheme_indices(true) {
                let end = index + grapheme.len();
                let count = std::iter::from_fn(|| zeros.next_if(|&cluster| cluster < end)).count();
                if count == 0 {
                    continue;
                }
                let mut remaining = count;
                for (relative, character) in grapheme.char_indices().filter(|&(_, c)| uncovered(c))
                {
                    if shape_face_with_font(stretch.face, font, character.encode_utf8(&mut [0; 4]))?
                        .glyphs
                        .iter()
                        .any(|placed| placed.glyph == 0)
                    {
                        missing.push((offset + index + relative, character));
                        remaining -= 1;
                        if remaining == 0 {
                            break;
                        }
                    }
                }
            }
        }
        offset += stretch.text.len();
        Ok(())
    })?;
    Ok(missing)
}

/// Builds one private-use font rule for the supplied primary face. Its sole mapping refers to
/// a copy of the primary `.notdef`, never to any unsupported source character.
///
/// # Errors
/// Returns an error if the primary font's outline or metrics cannot be read.
pub fn notdef_font_css(face: &Face) -> Result<(String, String), TextError> {
    let data = display_font(face)?;
    let name = format!("fg-notdef-{:016x}", crate::embed::fnv1a(&data));
    let payload = base64::engine::general_purpose::STANDARD.encode(data);
    let css = format!(
        "@font-face{{font-family:{name};src:url(data:font/ttf;base64,{payload});unicode-range:U+E000}}\
         .{name}{{font-family:{name};font-weight:400;font-style:normal;font-synthesis:none}}"
    );
    Ok((name, css))
}

fn display_font(face: &Face) -> Result<Vec<u8>, TextError> {
    let font = face.font()?;
    let reference = FontRef::new(face.data()).map_err(|_| TextError::InvalidFont)?;
    let advance = font.glyph_metrics().h_advance(GlyphId::NOTDEF) as u16;
    let glyph = glyph_outline(font)?;
    let bounds = glyph.bbox().unwrap_or_default();
    let (points, contours) = match &glyph {
        Glyph::Simple(glyph) => (
            glyph
                .contours
                .iter()
                .map(|contour| contour.len())
                .sum::<usize>(),
            glyph.contours.len(),
        ),
        _ => (0, 0),
    };
    if points > usize::from(u16::MAX) || contours >= i16::MAX as usize {
        return Err(font_error("notdef outline exceeds TrueType limits"));
    }
    let points = points as u16;
    let contours = contours as u16;
    let (glyf, loca) = if matches!(glyph, Glyph::Empty) {
        // A browser requires a glyf table even when both glyphs have no outlines. Supply a
        // zero-contour header and an empty instruction array for the mapped glyph.
        (None, Loca::new(vec![0, 0, 12]))
    } else {
        let mut glyphs = GlyfLocaBuilder::new();
        glyphs.add_glyph(&Glyph::Empty).map_err(font_error)?;
        glyphs.add_glyph(&glyph).map_err(font_error)?;
        let (glyf, loca, _) = glyphs.build();
        (Some(glyf), loca)
    };
    let head = Head {
        units_per_em: font.units_per_em(),
        x_min: bounds.x_min,
        y_min: bounds.y_min,
        x_max: bounds.x_max,
        y_max: bounds.y_max,
        index_to_loc_format: loca.format() as i16,
        ..Head::default()
    };
    let mut hhea: write_fonts::tables::hhea::Hhea = reference
        .hhea()
        .map(|table| table.to_owned_table())
        .unwrap_or_default();
    if hhea.ascender == FWord::new(0) && hhea.descender == FWord::new(0) {
        let metrics = crate::font_metrics(face, f64::from(font.units_per_em()))?;
        hhea.ascender = FWord::new(metrics.ascent as i16);
        hhea.descender = FWord::new(-metrics.descent as i16);
        hhea.line_gap = FWord::new(metrics.line_gap as i16);
    }
    hhea.advance_width_max = UfWord::new(advance);
    hhea.min_left_side_bearing = FWord::new(bounds.x_min);
    hhea.min_right_side_bearing = FWord::new((i32::from(advance) - i32::from(bounds.x_max)) as i16);
    hhea.x_max_extent = FWord::new(bounds.x_max);
    hhea.number_of_h_metrics = 2;
    let hmtx = Hmtx::new(
        vec![
            LongMetric::new(0, 0),
            LongMetric::new(advance, bounds.x_min),
        ],
        Vec::new(),
    );
    let maxp = Maxp {
        num_glyphs: 2,
        max_points: Some(points),
        max_contours: Some(contours),
        max_composite_points: Some(0),
        max_composite_contours: Some(0),
        max_zones: Some(1),
        max_twilight_points: Some(0),
        max_storage: Some(0),
        max_function_defs: Some(0),
        max_instruction_defs: Some(0),
        max_stack_elements: Some(0),
        max_size_of_instructions: Some(0),
        max_component_elements: Some(0),
        max_component_depth: Some(0),
    };
    let cmap = Cmap::from_mappings([(NOTDEF_MARKER, GlyphId::new(1))]).map_err(font_error)?;
    let mut builder = FontBuilder::new();
    if let Some(os2) = reference.table_data(Tag::new(b"OS/2")) {
        builder.add_raw(Tag::new(b"OS/2"), os2.as_bytes());
    }
    builder
        .add_table(&head)
        .and_then(|builder| builder.add_table(&hhea))
        .and_then(|builder| builder.add_table(&hmtx))
        .and_then(|builder| builder.add_table(&maxp))
        .and_then(|builder| builder.add_table(&cmap))
        .and_then(|builder| builder.add_table(&display_name(&reference)))
        .and_then(|builder| builder.add_table(&Post::default()))
        .and_then(|builder| builder.add_table(&loca))
        .map_err(font_error)?;
    if let Some(glyf) = glyf {
        builder.add_table(&glyf).map_err(font_error)?;
    } else {
        builder.add_raw(Tag::new(b"glyf"), &[0u8; 12][..]);
    }
    Ok(builder.build())
}

fn display_name(source: &FontRef<'_>) -> Name {
    let mut records: Vec<_> = [
        (NameId::FAMILY_NAME, "Ferrigura Missing Glyph"),
        (NameId::SUBFAMILY_NAME, "Regular"),
        (NameId::FULL_NAME, "Ferrigura Missing Glyph"),
        (NameId::POSTSCRIPT_NAME, "FerriguraMissingGlyph"),
    ]
    .into_iter()
    .map(|(id, name)| NameRecord::new(3, 1, 0x0409, id, name.to_owned().into()))
    .collect();
    if let Ok(name) = source.name() {
        let name: Name = name.to_owned_table();
        records.extend(name.name_record.into_iter().filter(|record| {
            record.platform_id == 3
                && record.encoding_id == 1
                && record.language_id == 0x0409
                && matches!(
                    record.name_id,
                    NameId::COPYRIGHT_NOTICE | NameId::LICENSE_DESCRIPTION | NameId::LICENSE_URL
                )
        }));
    }
    records.sort();
    records.dedup_by_key(|record| record.name_id);
    Name::new(records)
}

fn glyph_outline(font: &harfrust::font::Font) -> Result<Glyph, TextError> {
    let Some(outline) = font.outline_glyphs().get(GlyphId::NOTDEF) else {
        return Ok(Glyph::Empty);
    };
    let mut elements = Vec::new();
    outline
        .draw(&DrawOptions::new(), DrawMemory::Scratch, &mut elements)
        .map_err(font_error)?;
    let mut path = BezPath::new();
    let mut last = Point::ZERO;
    for element in elements {
        match element {
            PathElement::MoveTo { x, y } => {
                last = point(x, y);
                path.move_to(last);
            }
            PathElement::LineTo { x, y } => {
                last = point(x, y);
                path.line_to(last);
            }
            PathElement::QuadTo { cx0, cy0, x, y } => {
                last = point(x, y);
                path.quad_to(point(cx0, cy0), last);
            }
            PathElement::CurveTo {
                cx0,
                cy0,
                cx1,
                cy1,
                x,
                y,
            } => {
                let end = point(x, y);
                let curve = CubicBez::new(last, point(cx0, cy0), point(cx1, cy1), end);
                for (_, _, quad) in curve.to_quads(0.25) {
                    path.quad_to(quad.p1, quad.p2);
                }
                last = end;
            }
            PathElement::Close => path.close_path(),
        }
    }
    if path.is_empty() {
        Ok(Glyph::Empty)
    } else {
        SimpleGlyph::from_bezpath(&path)
            .map(Glyph::Simple)
            .map_err(font_error)
    }
}

fn point(x: f32, y: f32) -> Point {
    Point::new(f64::from(x), f64::from(y))
}

fn font_error(error: impl std::fmt::Debug) -> TextError {
    TextError::Subset(format!(
        "cannot build the missing-glyph display font: {error:?}"
    ))
}
