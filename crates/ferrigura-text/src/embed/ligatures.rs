//! Trim standard ligatures in registered fonts only when the result shapes identically.

use std::collections::{BTreeMap, BTreeSet};

use harfrust::{Buffer, Feature, font::Font};
use read_fonts::{
    FontRef, TableProvider,
    collections::IntSet,
    tables::gsub::{LigatureSubst, SubstitutionSubtables},
    types::{GlyphId, Tag},
};
use sha2::{Digest, Sha256};
use skera::{Plan, SubsetFlags};

use crate::Face;

/// Preserve run boundaries and weight without keeping label text in the cache.
pub(super) fn cache_key(face: &Face, texts: &[&str]) -> Option<[u8; 32]> {
    if texts.is_empty() {
        return None;
    }
    let mut digest = Sha256::new();
    digest.update(face.weight().css_value().to_le_bytes());
    for text in texts {
        digest.update(text.len().to_le_bytes());
        digest.update(text.as_bytes());
    }
    Some(digest.finalize().into())
}

type Dependencies = BTreeMap<GlyphId, Vec<GlyphId>>;

/// Inspect the ordinary subset, where skera has already limited the rules to
/// reachable glyphs. Multiple scripts can point at the same lookup.
fn dependencies(font: &FontRef<'_>) -> Option<Dependencies> {
    let gsub = font.gsub().ok()?;
    let features = gsub.feature_list().ok()?;
    let mut indices = BTreeSet::new();
    for record in features.feature_records() {
        if record.feature_tag() == Tag::new(b"liga") {
            let feature = record.feature(features.offset_data()).ok()?;
            indices.extend(feature.lookup_list_indices().iter().map(|i| i.get()));
        }
    }
    let lookups = gsub.lookup_list().ok()?.lookups();
    let mut deps = Dependencies::new();
    for index in indices {
        let lookup = lookups.get(usize::from(index)).ok()?;
        let SubstitutionSubtables::Ligature(tables) = lookup.subtables().ok()? else {
            return None;
        };
        for table in tables.iter() {
            let LigatureSubst::Format1(table) = table.ok()? else {
                return None;
            };
            for (first, set) in table
                .coverage()
                .ok()?
                .iter()
                .zip(table.ligature_sets().iter())
            {
                for rule in set.ok()?.ligatures().iter() {
                    let rule = rule.ok()?;
                    let components = rule.component_glyph_ids();
                    if components.len() + 1 != usize::from(rule.component_count()) {
                        return None;
                    }
                    let inputs = deps.entry(rule.ligature_glyph().into()).or_default();
                    inputs.push(first);
                    inputs.extend(components.iter().map(|g| GlyphId::from(g.get())));
                }
            }
        }
    }
    (!deps.is_empty()).then_some(deps)
}

#[derive(PartialEq)]
struct Glyph {
    id: GlyphId,
    cluster: u32,
    position: [i32; 4],
}

/// Compare in the ordinary subset's glyph ID space. Remap the source IDs
/// forward and the candidate IDs backward, rejecting any unmapped glyph.
fn shape(
    font: &Font,
    texts: &[&str],
    tabular: bool,
    ids: &BTreeMap<GlyphId, GlyphId>,
) -> Option<Vec<Vec<Glyph>>> {
    let mut buffer = Buffer::default();
    // The figures flag is diagram-wide. Verify both modes for every label.
    let tnum = [Feature::new(harfrust::Tag::new(b"tnum"), 1, ..)];
    [&[][..], &tnum[..]]
        .into_iter()
        .take(1 + usize::from(tabular))
        .flat_map(|features| texts.iter().map(move |text| (features, text)))
        .map(|(features, text)| {
            crate::measure::shape_into(font, None, text, features, &mut buffer).ok()?;
            buffer
                .glyph_infos()
                .iter()
                .zip(buffer.glyph_positions())
                .map(|(info, p)| {
                    Some(Glyph {
                        id: *ids.get(&GlyphId::new(info.glyph_id))?,
                        cluster: info.cluster,
                        position: [p.x_advance, p.y_advance, p.x_offset, p.y_offset],
                    })
                })
                .collect()
        })
        .collect()
}

pub(super) fn optimize(
    face: &Face,
    texts: &[&str],
    bytes: &[u8],
    plan: &Plan,
    unicodes: &IntSet<u32>,
    tabular: bool,
) -> Option<Vec<u8>> {
    let font = FontRef::new(bytes).ok()?;
    let mut unused = dependencies(&font)?;
    let ids = plan.old_to_new_glyph_mapping().collect();
    let runs = shape(face.font().ok()?, texts, tabular, &ids)?;

    // A final ligature may consume earlier ligatures. Visit each output at
    // most once, even when different lookup paths depend on each other.
    let mut pending: Vec<_> = runs.iter().flatten().map(|g| g.id).collect();
    while let Some(id) = pending.pop() {
        if let Some(inputs) = unused.remove(&id) {
            pending.extend(inputs);
        }
    }
    if unused.is_empty() {
        return None;
    }
    let keep = ids
        .into_values()
        .filter(|id| !unused.contains_key(id))
        .collect();
    let sets = &*super::PLAN_SETS;
    let reduced = Plan::new(
        &keep,
        unicodes,
        &font,
        SubsetFlags::SUBSET_FLAGS_NO_HINTING | SubsetFlags::SUBSET_FLAGS_NO_LAYOUT_CLOSURE,
        &sets.no_tables,
        &sets.scripts,
        super::layout_features(tabular),
        &sets.embed_name_ids,
        &sets.languages,
    );
    super::apply_plan(&font, &reduced)
        .ok()
        .filter(|candidate| candidate.len() < bytes.len())
        .filter(|candidate| {
            Font::new(candidate.clone(), 0).is_some_and(|font| {
                let check = crate::fonts::at_weight(&font, face.weight());
                let inverse = reduced
                    .old_to_new_glyph_mapping()
                    .map(|(old, new)| (new, old))
                    .collect();
                shape(&check, texts, tabular, &inverse).as_ref() == Some(&runs)
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FontFamily, FontStyle, FontWeight, defaults::fixture_face};
    use write_fonts::FontBuilder;

    #[test]
    fn only_complete_standard_ligature_lookups_are_eligible() {
        // Minimal GSUB with a single "liga" feature, lookup and two-input rule.
        let words: &[u16] = &[
            1, 0, 0, 10, 24, // header
            1, 0x6c69, 0x6761, 8, 0, 1, 0, // feature list
            1, 4, 4, 0, 1, 8, // lookup list and lookup
            1, 8, 1, 14, // ligature substitution
            1, 1, 1, // coverage
            1, 4, 3, 2, 2, // ligature set and ligature
        ];
        let parse = |words: &[u16]| {
            let table: Vec<_> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
            let mut builder = FontBuilder::new();
            builder.add_raw(Tag::new(b"GSUB"), table);
            let data = builder.build();
            dependencies(&FontRef::new(&data).unwrap())
        };
        assert_eq!(
            parse(words).unwrap()[&GlyphId::new(3)],
            [GlyphId::new(1), GlyphId::new(2)]
        );
        for end in 0..words.len() {
            assert!(parse(&words[..end]).is_none(), "truncated at {end}");
        }
        let mut discretionary = words.to_vec();
        discretionary[6] = 0x646c; // dlig
        discretionary[7] = 0x6967;
        assert!(parse(&discretionary).is_none());
        let mut extension = words.to_vec();
        extension[14] = 7; // Extension lookup with an unknown inner lookup type.
        extension[19] = 99;
        assert!(parse(&extension).is_none());
        // Bad feature offset, unknown lookup type, non-ligature lookup,
        // unsupported wide glyph IDs and bad coverage offset.
        for (index, value) in [(8, 999), (14, 99), (14, 1), (18, 2), (19, 999)] {
            let mut invalid = words.to_vec();
            invalid[index] = value;
            assert!(parse(&invalid).is_none());
        }
    }

    #[test]
    fn missing_source_data_or_glyph_mappings_keep_the_original_subset() {
        let face = fixture_face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal);
        let chars = [u32::from('f'), u32::from('i')].into_iter().collect();
        let (bytes, plan) = super::super::subset_data(
            face.data(),
            &chars,
            &super::super::PLAN_SETS.embed_name_ids,
            false,
            true,
        )
        .unwrap();
        assert!(optimize(face, &["if"], &[], &plan, &chars, false).is_none());
        assert!(optimize(face, &["other"], &bytes, &plan, &chars, false).is_none());
        let mut missing = face.clone();
        missing.font = Default::default();
        missing.data = crate::fonts::FontData::Default(usize::MAX);
        assert!(optimize(&missing, &["if"], &bytes, &plan, &chars, false).is_none());
    }
}
