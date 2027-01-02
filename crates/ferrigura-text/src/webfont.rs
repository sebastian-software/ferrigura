//! SVG export of the two digest-verified Ferrigura Sans designs only.
//! Registered fonts and the public TTF subsetting API keep their original formats.

use crate::{Face, FontStyle, TextError};
use read_fonts::{FontRef, TableProvider, types::Tag};
use std::sync::OnceLock;
use write_fonts::{
    FontBuilder,
    from_obj::ToOwnedTable,
    tables::{
        gdef::Gdef,
        gpos::{
            AnchorTable, Gpos, MarkArray, MarkBasePos, MarkMarkPos, PairPos, PositionLookup,
            ValueRecord,
        },
        gsub::{Gsub, LigatureSubst, SubstitutionLookup},
    },
};

/// The verified Sans files map their five standard ligature glyphs to U+FB00..U+FB04.
/// The corresponding glyph IDs differ between upright and italic. Each slot is
/// zero unless a shaped run actually uses the ligature.
#[derive(Clone, Copy, Default, Hash, PartialEq, Eq)]
pub(super) struct Ligatures([u32; 5]);

impl Ligatures {
    pub fn include(&mut self, run: crate::Run<'_, '_>) -> Result<(), TextError> {
        let font = run.face.font()?;
        crate::measure::shape_face_with_font(run.face, font, run.text).map(|shaped| {
            let cmap = font.charmap();
            for (slot, cp) in self.0.iter_mut().zip(0xfb00_u32..=0xfb04) {
                if let Some(id) = cmap.map_unicode(cp)
                    && shaped.glyphs.iter().any(|g| g.glyph == id.to_u32())
                {
                    *slot = id.to_u32();
                }
            }
        })
    }

    pub fn is_empty(self) -> bool {
        self == Self::default()
    }

    /// Filter just the independent standard ligature lookup before skera computes
    /// the layout closure. In particular, keep composition and tabular digits.
    pub fn filter(self, source: &[u8]) -> Result<Vec<u8>, TextError> {
        let font = FontRef::new(source).map_err(|_| TextError::InvalidFont)?;
        let gsub: Gsub = font
            .gsub()
            .map_err(|_| TextError::InvalidFont)?
            .to_owned_table();
        self.filter_table(font, gsub)
    }

    fn filter_table(self, font: FontRef<'_>, mut gsub: Gsub) -> Result<Vec<u8>, TextError> {
        let features = gsub.feature_list.as_ref().ok_or(TextError::InvalidFont)?;
        let liga = features
            .feature_records
            .iter()
            .find(|f| f.feature_tag == Tag::new(b"liga"))
            .ok_or(TextError::InvalidFont)?;
        let [index] = liga.feature.lookup_list_indices.as_slice() else {
            return Err(TextError::InvalidFont);
        };
        let list = gsub.lookup_list.as_mut().ok_or(TextError::InvalidFont)?;
        let Some(SubstitutionLookup::Ligature(lookup)) = list
            .lookups
            .get_mut(usize::from(*index))
            .map(|l| l.as_mut())
        else {
            return Err(TextError::InvalidFont);
        };
        for sub in &mut lookup.subtables {
            let LigatureSubst::Format1(table) = sub.as_mut() else {
                return Err(TextError::InvalidFont);
            };
            for set in &mut table.ligature_sets {
                set.ligatures
                    .retain(|l| self.0.contains(&u32::from(l.ligature_glyph.to_u16())));
            }
        }
        let mut builder = FontBuilder::new();
        builder
            .add_table(&gsub)
            .map_err(|e| TextError::Subset(e.to_string()))?;
        Ok(builder.copy_missing_tables(font).build())
    }
}

/// At the default weight, glyf and hmtx already contain exactly the required data.
/// Remove variation references from positioning as well, before subsetting. Do this
/// at most once per style. The layout formats here belong to the pinned inputs.
pub(super) fn regular(face: &Face) -> Result<&'static [u8], TextError> {
    static REGULAR: [OnceLock<Result<Vec<u8>, TextError>>; 2] = [const { OnceLock::new() }; 2];
    let data = face.data();
    if data.is_empty() {
        return Err(TextError::InvalidFont);
    }
    REGULAR[usize::from(face.style() == FontStyle::Italic)]
        .get_or_init(|| freeze(data))
        .as_deref()
        .map_err(Clone::clone)
}

fn anchor(a: &mut AnchorTable) {
    if let AnchorTable::Format3(v) = a {
        *a = AnchorTable::format_1(v.x_coordinate, v.y_coordinate);
    }
}

fn marks(array: &mut MarkArray) {
    for mark in &mut array.mark_records {
        anchor(&mut mark.mark_anchor);
    }
}

fn freeze(data: &[u8]) -> Result<Vec<u8>, TextError> {
    let font = FontRef::new(data).map_err(|_| TextError::InvalidFont)?;
    let gpos: Gpos = font
        .gpos()
        .map_err(|_| TextError::InvalidFont)?
        .to_owned_table();
    let gdef: Gdef = font
        .gdef()
        .map_err(|_| TextError::InvalidFont)?
        .to_owned_table();
    freeze_layout(&font, gpos, gdef)
}

fn freeze_layout(font: &FontRef<'_>, mut gpos: Gpos, mut gdef: Gdef) -> Result<Vec<u8>, TextError> {
    gdef.item_var_store = Default::default();
    let list = gpos.lookup_list.as_mut().ok_or(TextError::InvalidFont)?;
    for lookup in &mut list.lookups {
        match lookup.as_mut() {
            PositionLookup::Pair(pairs) => {
                for sub in &mut pairs.subtables {
                    let kern = |v: &mut ValueRecord| {
                        *v = ValueRecord::new().with_x_advance(v.x_advance.unwrap_or_default())
                    };
                    match sub.as_mut() {
                        PairPos::Format1(t) => {
                            for set in &mut t.pair_sets {
                                for pair in &mut set.pair_value_records {
                                    kern(&mut pair.value_record1);
                                }
                            }
                        }
                        PairPos::Format2(t) => {
                            for row in &mut t.class1_records {
                                for pair in &mut row.class2_records {
                                    kern(&mut pair.value_record1);
                                }
                            }
                        }
                        _ => return Err(TextError::InvalidFont),
                    }
                }
            }
            PositionLookup::MarkToBase(bases) => {
                for sub in &mut bases.subtables {
                    let MarkBasePos::Format1(t) = sub.as_mut() else {
                        return Err(TextError::InvalidFont);
                    };
                    marks(&mut t.mark_array);
                    for base in &mut t.base_array.base_records {
                        for a in base.base_anchors.iter_mut().filter_map(|a| a.as_mut()) {
                            anchor(a);
                        }
                    }
                }
            }
            PositionLookup::MarkToMark(pairs) => {
                for sub in &mut pairs.subtables {
                    let MarkMarkPos::Format1(t) = sub.as_mut() else {
                        return Err(TextError::InvalidFont);
                    };
                    marks(&mut t.mark1_array);
                    for mark in &mut t.mark2_array.mark2_records {
                        for a in mark.mark2_anchors.iter_mut().filter_map(|a| a.as_mut()) {
                            anchor(a);
                        }
                    }
                }
            }
            _ => return Err(TextError::InvalidFont),
        }
    }
    let mut builder = FontBuilder::new();
    builder
        .add_table(&gpos)
        .and_then(|b| b.add_table(&gdef))
        .map_err(|e| TextError::Subset(e.to_string()))?;
    for record in font.table_directory().table_records() {
        let tag = record.tag();
        if !builder.contains(tag)
            && !matches!(&tag.to_be_bytes(), b"gvar" | b"fvar" | b"HVAR" | b"STAT")
        {
            builder.add_raw(
                tag,
                font.table_data(tag)
                    .ok_or(TextError::InvalidFont)?
                    .as_bytes(),
            );
        }
    }
    Ok(builder.build())
}

// WOFF2 section 4.1. Only the tags in the bundled subsets need short codes.
fn flag(tag: Tag) -> u8 {
    match &tag.to_be_bytes() {
        b"cmap" => 0,
        b"head" => 1,
        b"hhea" => 2,
        b"hmtx" => 3,
        b"maxp" => 4,
        b"name" => 5,
        b"OS/2" => 6,
        b"post" => 7,
        b"glyf" => 0xc0 | 10,
        b"loca" => 0xc0 | 11,
        b"gasp" => 17,
        b"GDEF" => 26,
        b"GPOS" => 27,
        b"GSUB" => 28,
        b"fvar" => 47,
        b"gvar" => 48,
        _ => 63,
    }
}

fn base128(mut n: u32, out: &mut Vec<u8>) {
    let mut bytes = [0; 5];
    let mut i = 4;
    bytes[i] = (n & 127) as u8;
    while n >= 128 {
        i -= 1;
        n >>= 7;
        bytes[i] = (n & 127) as u8 | 128;
    }
    out.extend_from_slice(&bytes[i..]);
}

/// WOFF2 with null transforms (version 3 for glyf and loca, 0 otherwise).
/// This keeps the subset's glyphs and metrics intact and needs only a Brotli encoder.
pub(super) fn encode(ttf: &[u8]) -> Result<Vec<u8>, TextError> {
    let font = FontRef::new(ttf).map_err(|_| TextError::InvalidFont)?;
    let records = font.table_directory().table_records();
    let mut out = vec![0; 48];
    out[..4].copy_from_slice(b"wOF2");
    out[4..8].copy_from_slice(&ttf[..4]);
    out[12..14].copy_from_slice(&(records.len() as u16).to_be_bytes());
    out[16..20].copy_from_slice(&(ttf.len() as u32).to_be_bytes());
    let mut payload = Vec::with_capacity(ttf.len());
    for rec in records {
        let tag = rec.tag();
        let code = flag(tag);
        out.push(code);
        if code == 63 {
            out.extend_from_slice(&tag.to_be_bytes());
        }
        base128(rec.length(), &mut out);
        let start = payload.len();
        payload.extend_from_slice(
            font.table_data(tag)
                .ok_or(TextError::InvalidFont)?
                .as_bytes(),
        );
        if tag == Tag::new(b"head") {
            // head.flags bit 11 signals lossless compression.
            *payload.get_mut(start + 16).ok_or(TextError::InvalidFont)? |= 8;
            out[24..28].copy_from_slice(&payload[start + 4..start + 8]);
        }
    }
    compress(payload.as_slice(), &mut out).map(|compressed| {
        out.resize(out.len().next_multiple_of(4), 0);
        let len = out.len() as u32;
        out[8..12].copy_from_slice(&len.to_be_bytes());
        out[20..24].copy_from_slice(&(compressed as u32).to_be_bytes());
        out
    })
}

fn compress(mut payload: impl std::io::Read, out: &mut Vec<u8>) -> Result<usize, TextError> {
    let params = brotli::enc::BrotliEncoderParams {
        quality: 3,
        lgwin: 16,
        ..Default::default()
    };
    brotli::BrotliCompress(&mut payload, out, &params).map_err(|e| TextError::Subset(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FontFamily, FontWeight, defaults::fixture_face};
    use write_fonts::tables::layout::Lookup;

    #[test]
    fn propagates_compression_errors() {
        struct Broken;
        impl std::io::Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("read failed"))
            }
        }
        assert_eq!(
            compress(Broken, &mut Vec::new()),
            Err(TextError::Subset("read failed".into()))
        );
    }

    fn sans() -> &'static [u8] {
        fixture_face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal).data()
    }

    fn record<'a>(data: &'a mut [u8], tag: &[u8; 4]) -> &'a mut [u8] {
        data[12..]
            .as_chunks_mut::<16>()
            .0
            .iter_mut()
            .find(|r| r[..4] == tag[..])
            .unwrap()
    }

    #[test]
    fn rejects_incompatible_standard_ligature_tables() {
        let font = FontRef::new(sans()).unwrap();
        let selection = Ligatures::default();
        let gsub: Gsub = font.gsub().unwrap().to_owned_table();
        let mut missing = sans().to_vec();
        record(&mut missing, b"GSUB")[..4].copy_from_slice(b"none");
        assert_eq!(selection.filter(&missing), Err(TextError::InvalidFont));
        let check = |table| {
            assert_eq!(
                selection.filter_table(font.clone(), table),
                Err(TextError::InvalidFont)
            )
        };
        let mut no_features = gsub.clone();
        no_features.feature_list = None.into();
        check(no_features);
        let mut no_lookups = gsub.clone();
        no_lookups.lookup_list = None.into();
        check(no_lookups);
        for indices in [None, Some(vec![0, 1]), Some(vec![1])] {
            let mut table = gsub.clone();
            let records = &mut table.feature_list.as_mut().unwrap().feature_records;
            // The pinned fonts have one direct standard ligature lookup.
            let feature = records
                .iter_mut()
                .find(|f| f.feature_tag == Tag::new(b"liga"))
                .unwrap();
            assert_eq!(feature.feature.lookup_list_indices, [0]);
            if let Some(indices) = indices {
                feature.feature.lookup_list_indices = indices;
            } else {
                feature.feature_tag = Tag::new(b"dlig");
            }
            check(table);
        }
        let mut unsupported = gsub.clone();
        unsupported.lookup_list.as_mut().unwrap().lookups[0] =
            SubstitutionLookup::Ligature(Lookup {
                subtables: vec![LigatureSubst::Format2(Default::default()).into()],
                ..Default::default()
            })
            .into();
        check(unsupported);
        let mut invalid = gsub;
        invalid.lookup_list.as_mut().unwrap().lookups[0] = SubstitutionLookup::Ligature(Lookup {
            mark_filtering_set: Some(0),
            ..Default::default()
        })
        .into();
        assert!(matches!(
            selection.filter_table(font, invalid),
            Err(TextError::Subset(_))
        ));
    }

    #[test]
    fn rejects_missing_or_truncated_tables() {
        assert_eq!(freeze(&[]), Err(TextError::InvalidFont));
        assert_eq!(encode(&[]), Err(TextError::InvalidFont));
        for tag in [b"GDEF", b"GPOS", b"glyf"] {
            let mut broken = sans().to_vec();
            record(&mut broken, tag)[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
            assert_eq!(freeze(&broken), Err(TextError::InvalidFont));
            assert_eq!(encode(&broken), Err(TextError::InvalidFont));
        }
        let mut short = sans().to_vec();
        record(&mut short, b"head")[12..].copy_from_slice(&8u32.to_be_bytes());
        assert_eq!(encode(&short), Err(TextError::InvalidFont));
    }

    #[test]
    fn rejects_unexpected_layout_instead_of_leaving_variation_references() {
        let font = FontRef::new(sans()).unwrap();
        assert_eq!(
            freeze_layout(
                &font,
                Gpos {
                    lookup_list: None.into(),
                    ..Default::default()
                },
                Gdef::default()
            ),
            Err(TextError::InvalidFont)
        );
        let mut malformed: Gpos = font.gpos().unwrap().to_owned_table();
        malformed.lookup_list.as_mut().unwrap().lookups[0] = PositionLookup::Pair(Lookup {
            mark_filtering_set: Some(0),
            ..Default::default()
        })
        .into();
        assert!(matches!(
            freeze_layout(&font, malformed, Gdef::default()),
            Err(TextError::Subset(_))
        ));
        for lookup in [
            PositionLookup::Single(Lookup::default()),
            PositionLookup::Pair(Lookup {
                subtables: vec![PairPos::Format3(Default::default()).into()],
                ..Default::default()
            }),
            PositionLookup::MarkToBase(Lookup {
                subtables: vec![MarkBasePos::Format2(Default::default()).into()],
                ..Default::default()
            }),
            PositionLookup::MarkToMark(Lookup {
                subtables: vec![MarkMarkPos::Format2(Default::default()).into()],
                ..Default::default()
            }),
        ] {
            let mut gpos: Gpos = font.gpos().unwrap().to_owned_table();
            gpos.lookup_list.as_mut().unwrap().lookups[0] = lookup.into();
            assert_eq!(
                freeze_layout(&font, gpos, Gdef::default()),
                Err(TextError::InvalidFont)
            );
        }
    }
}
