//! The public, local-font path: ownership, resolution, fallback, metrics, and embedding.

mod support;

use ferrigura_text::{
    FontRegistry, FontStyle, FontWeight, Run, embed_runs, fallback_runs, measure, measure_box,
    measure_data, subset_face, text_box, wrap_line,
};
use support::{chromium, entries, number, size_of, style_of};

fn registry() -> FontRegistry {
    let mut fonts = FontRegistry::new();
    for (family, file, weight, style) in [
        (
            "Fixture Sans",
            "LexicaUltralegible-Regular.ttf",
            FontWeight::Normal,
            FontStyle::Normal,
        ),
        (
            "Fixture Sans",
            "LexicaUltralegible-Bold.ttf",
            FontWeight::Bold,
            FontStyle::Normal,
        ),
        (
            "Fixture Mono",
            "AtkinsonHyperlegibleMono-Regular.ttf",
            FontWeight::Normal,
            FontStyle::Normal,
        ),
        (
            "Fixture Mono",
            "AtkinsonHyperlegibleMono-Italic.ttf",
            FontWeight::Normal,
            FontStyle::Italic,
        ),
        (
            "Arrows",
            "NotoSansMath-Regular-Arrows.ttf",
            FontWeight::Normal,
            FontStyle::Normal,
        ),
        (
            "Emoji",
            "TwemojiMozilla-COLRv0-Emoji.ttf",
            FontWeight::Normal,
            FontStyle::Normal,
        ),
    ] {
        fonts
            .register_file(
                family,
                format!(
                    "{}/tests/fixtures/defaults/fonts/{file}",
                    env!("CARGO_MANIFEST_DIR")
                ),
                weight,
                style,
            )
            .unwrap();
    }
    fonts
}

#[test]
fn missing_glyph_diagnostic_names_each_codepoint() {
    let error = ferrigura_text::TextError::MissingGlyph {
        sequence: "e\u{301}\u{200d}😀".into(),
        family: "Fixture Sans".into(),
        byte_offset: 4,
    };
    assert_eq!(
        error.to_string(),
        "selected font for \"Fixture Sans\" cannot shape \"e\\u{301}\\u{200d}😀\" (U+0065 U+0301 U+200D U+1F600) at text byte 4"
    );
}

#[test]
fn visible_grapheme_preflight_uses_registered_fallback_and_reports_offsets() {
    use ferrigura_text::{TextError, checked_fallback_runs};
    let mut fonts = registry();
    let without_fallback = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert!(matches!(
        checked_fallback_runs(
            Run {
                face: &without_fallback,
                text: "→"
            },
            "Fixture Sans"
        ),
        Err(TextError::MissingGlyph { .. })
    ));
    fonts.set_fallbacks(["Arrows", "Emoji"]);
    let face = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert!(
        checked_fallback_runs(
            Run {
                face: &face,
                text: "A →\n"
            },
            "Fixture Sans, Arrows"
        )
        .is_ok()
    );
    assert_eq!(
        checked_fallback_runs(
            Run {
                face: &face,
                text: "A → 漢"
            },
            "Fixture Sans, Arrows"
        )
        .map(|_| ()),
        Err(TextError::MissingGlyph {
            sequence: "漢".into(),
            family: "Fixture Sans, Arrows".into(),
            byte_offset: 6,
        })
    );
    checked_fallback_runs(
        Run {
            face: &face,
            text: "e\u{301} A\u{fe0f} A\u{200d}B A\u{200b}B 😀\u{200d}😀",
        },
        "Fixture Sans",
    )
    .unwrap();
    // The current selector can split one grapheme across faces. Validate and return those exact
    // runs, rather than finding a different face that can shape the grapheme on its own.
    let selected = checked_fallback_runs(
        Run {
            face: &face,
            text: "→\u{fe0f}",
        },
        "Fixture Sans, Arrows",
    )
    .unwrap();
    assert_eq!(selected.len(), 2);
    assert_eq!(selected[0].face.family_name(), "Arrows");
    assert_eq!(selected[1].face.family_name(), "Fixture Sans");
}

#[test]
fn embedding_groups_shared_and_separately_registered_equal_faces() {
    let first = registry()
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let second = registry()
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert!(!std::ptr::eq(first.data(), second.data()));
    let runs = [
        Run {
            text: "A",
            face: &first,
        },
        Run {
            text: "B",
            face: &first,
        },
        Run {
            text: "C",
            face: &second,
        },
    ];
    let combined = [Run {
        text: "ABC",
        face: &first,
    }];
    assert_eq!(embed_runs(&runs).unwrap(), embed_runs(&combined).unwrap());
}

#[test]
fn a_resolved_face_outlives_its_registry_and_supplied_bytes() {
    let face = {
        let mut fonts = registry();
        fonts.set_fallbacks(["Arrows"]);
        fonts
            .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
            .unwrap()
    };
    assert_eq!(face.family_name(), "Fixture Sans");
    assert!(measure(&face, "AV →", 16.0).unwrap() > 0.0);
    assert!(!wrap_line("AV → AV", &face, 16.0, 30.0).unwrap().is_empty());
    assert!(measure_box(&face, "AV →", 16.0).unwrap().width() > 0.0);
    let families = embed_runs(&[Run {
        text: "AV →",
        face: &face,
    }])
    .unwrap();
    assert_eq!(families.len(), 2);
    assert!(families.iter().any(|family| family.source_name == "Arrows"));
}

#[test]
fn family_lists_honor_quotes_order_case_and_explicit_fallbacks() {
    let mut fonts = registry();
    fonts
        .register(
            "Name, with comma",
            include_bytes!("fixtures/defaults/fonts/AtkinsonHyperlegibleMono-Regular.ttf").to_vec(),
            FontWeight::Normal,
            FontStyle::Normal,
        )
        .unwrap();
    let face = fonts
        .resolve(
            "Missing, 'name, with comma', Fixture Sans",
            FontWeight::Normal,
            FontStyle::Normal,
        )
        .unwrap();
    assert_eq!(face.family_name(), "Name, with comma");
    assert!(
        FontRegistry::new()
            .resolve("sans-serif", FontWeight::Normal, FontStyle::Normal)
            .unwrap_err()
            .to_string()
            .contains("register")
    );
    fonts.set_fallbacks(["Arrows"]);
    assert!(
        fonts
            .resolve("Unknown", FontWeight::Normal, FontStyle::Normal)
            .is_err()
    );
    let face = fonts
        .resolve(
            "Fixture Sans, Arrows",
            FontWeight::Normal,
            FontStyle::Normal,
        )
        .unwrap();
    let runs = fallback_runs(Run {
        text: "A→B",
        face: &face,
    });
    assert_eq!(
        runs.iter()
            .map(|run| run.face.family_name())
            .collect::<Vec<_>>(),
        ["Fixture Sans", "Arrows", "Fixture Sans"]
    );
    assert_eq!(
        measure(&face, "A→B", 16.0).unwrap(),
        runs.iter()
            .map(|run| measure(run.face, run.text, 16.0).unwrap())
            .sum::<f64>()
    );
}

#[test]
fn weight_and_italic_choose_registered_designs_without_synthesis() {
    let fonts = registry();
    let face = fonts
        .resolve("Fixture Sans", FontWeight::Number(620), FontStyle::Italic)
        .unwrap();
    assert_eq!(face.weight(), FontWeight::Bold);
    assert_eq!(face.style(), FontStyle::Normal);
    let face = fonts
        .resolve("Fixture Mono", FontWeight::Bold, FontStyle::Italic)
        .unwrap();
    assert_eq!(face.weight(), FontWeight::Normal);
    assert_eq!(face.style(), FontStyle::Italic);
}

#[test]
fn registered_mono_metrics_match_chromium_at_every_probed_size() {
    let fonts = registry();
    let regular = fonts
        .resolve("Fixture Mono", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let italic = fonts
        .resolve("Fixture Mono", FontWeight::Normal, FontStyle::Italic)
        .unwrap();
    let fixture = chromium();
    let mut checked = 0;
    for entry in entries(&fixture, "boxes") {
        let face = match style_of(&entry) {
            "mono-regular" => &regular,
            "mono-italic" => &italic,
            _ => continue,
        };
        let found = text_box(face, size_of(&entry)).unwrap();
        assert_eq!(found.ascent, number(&entry, "ascent"));
        assert_eq!(found.descent, number(&entry, "descent"));
        checked += 1;
    }
    assert!(checked > 60);
}

#[test]
fn registered_subsets_keep_widths_and_have_distinct_stable_names() {
    let fonts = registry();
    let sans = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let mono = fonts
        .resolve("Fixture Mono", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let text = "AVATAR";
    let subset = subset_face(&sans, text).unwrap();
    assert_eq!(
        measure(&sans, text, 16.0).unwrap(),
        measure_data(&subset, text, 16.0).unwrap()
    );
    let embedded = embed_runs(&[Run { text, face: &sans }, Run { text, face: &mono }]).unwrap();
    assert_eq!(embedded.len(), 2);
    assert_ne!(embedded[0].name, embedded[1].name);
    assert_eq!(
        embedded,
        embed_runs(&[Run { text, face: &mono }, Run { text, face: &sans }]).unwrap()
    );
}

#[test]
fn missing_glyphs_are_observable_and_remain_in_the_primary_face() {
    let fonts = registry();
    let face = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let missing = FontRegistry::missing_glyphs(&face, "漢漢");
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].character, '漢');
    assert!(missing[0].to_string().contains("U+6F22"));
    assert!(missing[0].to_string().contains("Fixture Sans"));
    let runs = fallback_runs(Run {
        text: "漢",
        face: &face,
    });
    assert_eq!(runs.len(), 1);
    assert!(std::ptr::eq(runs[0].face, face.as_ref()));
    let subset = subset_face(&face, "漢").unwrap();
    assert_eq!(
        measure(&face, "漢", 16.0).unwrap(),
        measure_data(&subset, "漢", 16.0).unwrap()
    );
}

#[test]
fn missing_glyph_display_font_does_not_claim_source_character_coverage() {
    use base64::Engine as _;
    use ferrigura_text::{NOTDEF_MARKER, notdef_font_css};
    use read_fonts::model::Font;
    use read_fonts::types::GlyphId;

    let fonts = registry();
    let face = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let empty_outline_subset = subset_face(&face, "A ").unwrap();
    for data in [
        face.data(),
        include_bytes!("fixtures/SourceCodePro-Regular.otf"),
        &empty_outline_subset,
    ] {
        let mut fonts = FontRegistry::new();
        fonts
            .register(
                "Primary",
                data.to_vec(),
                FontWeight::Normal,
                FontStyle::Normal,
            )
            .unwrap();
        let face = fonts
            .resolve("Primary", FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        let (_, css) = notdef_font_css(&face).unwrap();
        let encoded = css
            .split_once("base64,")
            .unwrap()
            .1
            .split_once(')')
            .unwrap()
            .0;
        let display = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        let font = Font::new(display.clone(), 0).unwrap();
        let map = font.charmap();
        assert_eq!(map.map_unicode(NOTDEF_MARKER), Some(GlyphId::new(1)));
        assert!(map.map_unicode('漢').is_none());
        assert_eq!(map.unicodes().count(), 1);
        assert_eq!(
            measure(&face, "漢", 16.0).unwrap(),
            measure_data(&display, "\u{e000}", 16.0).unwrap()
        );
    }
}

#[test]
fn missing_glyph_positions_skip_joiners_and_variation_selectors() {
    let fonts = registry();
    let face = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let text = "👩\u{200d}💻\u{fe0f}";
    assert_eq!(
        ferrigura_text::missing_glyph_positions(Run { text, face: &face }).unwrap(),
        [(0, '👩'), (7, '💻')],
    );
    assert_eq!(
        FontRegistry::missing_glyphs(&face, text)
            .into_iter()
            .map(|glyph| glyph.character)
            .collect::<Vec<_>>(),
        ['👩', '💻'],
    );
}

#[test]
fn registered_fallback_preflight_reports_uncovered_scripts_once_in_order() {
    let mut fonts = registry();
    fonts.set_fallbacks(["Arrows"]);
    let face = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    // The arrow is covered by the registered fallback; CJK and Arabic are not.
    let missing = FontRegistry::missing_glyphs(&face, "A → 漢م漢\n");
    assert_eq!(
        missing
            .iter()
            .map(|item| item.character)
            .collect::<Vec<_>>(),
        ['漢', 'م']
    );
    assert!(missing.iter().all(|item| item.family == "Fixture Sans"));
    assert!(FontRegistry::missing_glyphs(&face, "A →").is_empty());
}

#[test]
fn color_tables_survive_registration_and_embedding() {
    use read_fonts::{FontRef, TableProvider};
    let fonts = registry();
    let face = fonts
        .resolve("Emoji", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let subset = subset_face(&face, "😀").unwrap();
    let font = FontRef::new(&subset).unwrap();
    assert!(font.colr().is_ok());
    assert!(font.cpal().is_ok());
}

#[test]
fn malformed_data_and_weights_fail_at_registration() {
    let mut fonts = FontRegistry::new();
    assert!(
        fonts
            .register("Bad", vec![0, 1, 2], FontWeight::Normal, FontStyle::Normal)
            .is_err()
    );
    assert!(
        fonts
            .register("", vec![0], FontWeight::Normal, FontStyle::Normal)
            .is_err()
    );
    assert!(
        fonts
            .register("Bad", vec![0], FontWeight::Number(1001), FontStyle::Normal)
            .is_err()
    );
    assert!(
        fonts
            .register_file(
                "Missing",
                "/does/not/exist.ttf",
                FontWeight::Normal,
                FontStyle::Normal
            )
            .is_err()
    );
}

#[test]
fn rejects_nul_in_family_names() {
    use ferrigura_text::TextError;

    let mut fonts = FontRegistry::new();
    let data = include_bytes!("fixtures/defaults/fonts/LexicaUltralegible-Regular.ttf");
    assert!(matches!(
        fonts.register("With\0Nul", data.to_vec(), FontWeight::Normal, FontStyle::Normal),
        Err(TextError::Registration(message)) if message.contains("NUL")
    ));
    assert!(fonts.is_empty());
}

#[test]
fn rejects_a_missing_or_truncated_maximum_profile_table() {
    use ferrigura_text::TextError;
    use read_fonts::types::Tag;
    use read_fonts::{FontRef, TableProvider};
    use write_fonts::FontBuilder;

    let original = FontRef::new(include_bytes!(
        "fixtures/defaults/fonts/LexicaUltralegible-Regular.ttf"
    ))
    .unwrap();
    let maxp = Tag::new(b"maxp");
    let mut fonts = FontRegistry::new();
    for has_truncated_maxp in [false, true] {
        let mut builder = FontBuilder::new();
        for record in original.table_directory().table_records() {
            if record.tag() != maxp {
                builder.add_raw(
                    record.tag(),
                    original.data_for_tag(record.tag()).unwrap().as_bytes(),
                );
            }
        }
        if has_truncated_maxp {
            builder.add_raw(maxp, &[0_u8; 3][..]);
        }
        assert_eq!(
            fonts.register(
                "Fixture",
                builder.build(),
                FontWeight::Normal,
                FontStyle::Normal
            ),
            Err(TextError::InvalidFont)
        );
    }
    assert!(fonts.is_empty());
}

/// Replaces GPOS with a small synthetic table while keeping the fixture's outlines and cmap.
/// FontRef and the shaper read table offsets; sorting the directory keeps its tag lookup valid.
fn replace_gpos(tag: &[u8; 4], replacement: &[u8]) -> Vec<u8> {
    let mut data =
        include_bytes!("fixtures/defaults/fonts/LexicaUltralegible-Regular.ttf").to_vec();
    let count = u16::from_be_bytes(data[4..6].try_into().unwrap()) as usize;
    let mut records: Vec<[u8; 16]> = data[12..12 + count * 16].as_chunks::<16>().0.to_vec();
    let record = records
        .iter_mut()
        .find(|record| &record[..4] == b"GPOS")
        .unwrap();
    let offset = u32::from_be_bytes(record[8..12].try_into().unwrap()) as usize;
    let length = u32::from_be_bytes(record[12..16].try_into().unwrap()) as usize;
    assert!(replacement.len() <= length);
    data[offset..offset + replacement.len()].copy_from_slice(replacement);
    record[..4].copy_from_slice(tag);
    record[12..16].copy_from_slice(&(replacement.len() as u32).to_be_bytes());
    records.sort_by_key(|record| <[u8; 4]>::try_from(&record[..4]).unwrap());
    for (index, record) in records.iter().enumerate() {
        data[12 + index * 16..28 + index * 16].copy_from_slice(record);
    }
    data
}

#[test]
fn a_legacy_kern_only_font_keeps_kerning_after_registration_and_subsetting() {
    use read_fonts::{FontRef, TableProvider};
    let original = FontRef::new(include_bytes!(
        "fixtures/defaults/fonts/LexicaUltralegible-Regular.ttf"
    ))
    .unwrap();
    let cmap = original.cmap().unwrap();
    let a = cmap.map_codepoint('A').unwrap().to_u32() as u16;
    let v = cmap.map_codepoint('V').unwrap().to_u32() as u16;
    // One horizontal Microsoft kern-v0 pair with a -100 unit adjustment.
    let kern: Vec<u8> = [0_u16, 1, 0, 20, 1, 1, 6, 0, 0, a, v, (-100_i16) as u16]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
    let data = replace_gpos(b"kern", &kern);
    let font = FontRef::new(&data).unwrap();
    assert!(font.gpos().is_err());
    assert!(font.kern().is_ok());
    let mut fonts = FontRegistry::new();
    fonts
        .register("Legacy", data, FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let face = fonts
        .resolve("Legacy", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let kerned = measure(&face, "AV", 16.0).unwrap();
    let separate = measure(&face, "A", 16.0).unwrap() + measure(&face, "V", 16.0).unwrap();
    assert!(kerned < separate);
    let subset = subset_face(&face, "AV").unwrap();
    assert!(FontRef::new(&subset).unwrap().kern().is_ok());
    assert_eq!(measure_data(&subset, "AV", 16.0).unwrap(), kerned);
}

#[test]
fn opentype_svg_is_rejected_before_shaping_or_subsetting() {
    let mut fonts = FontRegistry::new();
    let data = replace_gpos(b"SVG ", &[0; 10]);
    let error = fonts
        .register("SVG", data, FontWeight::Normal, FontStyle::Normal)
        .unwrap_err();
    assert!(error.to_string().contains("OpenType-SVG"));
}

#[test]
fn metrics_select_typo_hhea_and_win_extents_from_supplied_font_tables() {
    use read_fonts::FontRef;
    use read_fonts::types::Tag;
    use write_fonts::FontBuilder;
    let original = FontRef::new(include_bytes!(
        "fixtures/defaults/fonts/LexicaUltralegible-Regular.ttf"
    ))
    .unwrap();
    for (name, use_typo, hhea, typo, expected) in [
        (
            "Hhea",
            false,
            [900_i16, -200, 100],
            [700_i16, -100, 50],
            [900.0, 200.0, 100.0],
        ),
        (
            "Typo",
            true,
            [900_i16, -200, 100],
            [700_i16, -100, 50],
            [700.0, 100.0, 50.0],
        ),
        ("Win", false, [0_i16; 3], [0_i16; 3], [1100.0, 300.0, 0.0]),
    ] {
        let mut hhea_data = original
            .table_data(Tag::new(b"hhea"))
            .unwrap()
            .as_bytes()
            .to_vec();
        for (index, value) in hhea.into_iter().enumerate() {
            hhea_data[4 + index * 2..6 + index * 2].copy_from_slice(&value.to_be_bytes());
        }
        let mut os2 = original
            .table_data(Tag::new(b"OS/2"))
            .unwrap()
            .as_bytes()
            .to_vec();
        let mut selection = u16::from_be_bytes(os2[62..64].try_into().unwrap());
        if use_typo {
            selection |= 1 << 7;
        } else {
            selection &= !(1 << 7);
        }
        os2[62..64].copy_from_slice(&selection.to_be_bytes());
        for (index, value) in typo.into_iter().enumerate() {
            os2[68 + index * 2..70 + index * 2].copy_from_slice(&value.to_be_bytes());
        }
        os2[74..76].copy_from_slice(&1100_u16.to_be_bytes());
        os2[76..78].copy_from_slice(&300_u16.to_be_bytes());
        let mut builder = FontBuilder::new();
        builder
            .add_raw(Tag::new(b"hhea"), hhea_data)
            .add_raw(Tag::new(b"OS/2"), os2)
            .copy_missing_tables(original.clone());
        let mut fonts = FontRegistry::new();
        fonts
            .register(name, builder.build(), FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        let face = fonts
            .resolve(name, FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        let found = ferrigura_text::font_metrics(&face, 1000.0).unwrap();
        assert_eq!(
            [found.ascent, found.descent, found.line_gap],
            expected,
            "{name}"
        );
    }
}

#[test]
fn registered_cff_and_cff2_subsets_keep_coverage_and_metrics() {
    use base64::Engine;
    use read_fonts::types::Tag;
    use read_fonts::{FontRef, TableProvider};

    const TEXT: &str = "Hello Café →";
    for (bytes, tag) in [
        (
            include_bytes!("fixtures/SourceCodePro-Regular.otf").as_slice(),
            Tag::new(b"CFF "),
        ),
        (
            include_bytes!("fixtures/FerriguraCff2Fixture-Regular.otf").as_slice(),
            Tag::new(b"CFF2"),
        ),
    ] {
        let source = FontRef::new(bytes).unwrap();
        assert!(source.table_data(tag).is_some());
        let mut fonts = FontRegistry::new();
        let style = FontStyle::Normal;
        let weight = FontWeight::Normal;
        fonts.register("Original", bytes, weight, style).unwrap();
        let face = fonts.resolve("Original", weight, style).unwrap();
        assert!(face.covers('Z'));

        let subset = subset_face(&face, TEXT).unwrap();
        let subset_font = FontRef::new(&subset).unwrap();
        assert!(subset_font.table_data(tag).is_some());
        assert!(subset.len() < bytes.len(), "{tag} must remove unused data");
        assert!(
            subset_font.maxp().unwrap().num_glyphs() < source.maxp().unwrap().num_glyphs(),
            "{tag} must remove unused outlines"
        );
        fonts
            .register("Subset", subset.clone(), weight, style)
            .unwrap();
        let subset_face = fonts.resolve("Subset", weight, style).unwrap();
        assert!(TEXT.chars().all(|character| subset_face.covers(character)));
        assert!(!subset_face.covers('Z'));
        assert_eq!(
            measure(&face, TEXT, 16.0).unwrap(),
            measure(&subset_face, TEXT, 16.0).unwrap(),
        );
        assert_eq!(
            text_box(&face, 16.0).unwrap(),
            text_box(&subset_face, 16.0).unwrap(),
        );
        let original_bounds = measure_box(&face, TEXT, 16.0).unwrap();
        assert!(original_bounds.width() > 0.0);
        assert_eq!(
            original_bounds,
            measure_box(&subset_face, TEXT, 16.0).unwrap(),
        );

        let embedded = embed_runs(&[Run {
            text: TEXT,
            face: &face,
        }])
        .unwrap();
        let (_, payload) = embedded[0].css.split_once("data:font/otf;base64,").unwrap();
        let (payload, _) = payload.split_once(')').unwrap();
        assert_eq!(
            base64::engine::general_purpose::STANDARD
                .decode(payload)
                .unwrap(),
            subset,
        );
    }
}

#[test]
fn replacing_a_face_keeps_old_handles_valid_but_rejects_conflicting_embedding() {
    let mut fonts = registry();
    let old = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    fonts
        .register(
            "fixture sans",
            include_bytes!("fixtures/defaults/fonts/AtkinsonHyperlegibleMono-Regular.ttf").to_vec(),
            FontWeight::Normal,
            FontStyle::Normal,
        )
        .unwrap();
    let new = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_ne!(
        measure(&old, "AV", 16.0).unwrap(),
        measure(&new, "AV", 16.0).unwrap()
    );
    assert!(
        embed_runs(&[Run {
            text: "AV",
            face: &old
        }])
        .is_ok()
    );
    assert!(
        embed_runs(&[Run {
            text: "AV",
            face: &new
        }])
        .is_ok()
    );
    let error = embed_runs(&[
        Run {
            text: "AV",
            face: &old,
        },
        Run {
            text: "AV",
            face: &new,
        },
    ])
    .unwrap_err();
    assert!(error.to_string().contains("different font data"));
    assert!(error.to_string().contains("Fixture Sans"));
}

#[test]
fn all_fallback_text_retains_the_primary_line_metrics() {
    let mut fonts = registry();
    fonts.set_fallbacks(["Arrows"]);
    let primary = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert!(!primary.covers('→'));
    let families = embed_runs(&[Run {
        text: "→",
        face: &primary,
    }])
    .unwrap();
    assert_eq!(families.len(), 2);
    let origin = families
        .iter()
        .find(|family| family.source_name == "Fixture Sans")
        .unwrap();
    let fallback = families
        .iter()
        .find(|family| family.source_name == "Arrows")
        .unwrap();
    assert_eq!(
        origin.css_family,
        format!("\"{}\", \"{}\"", origin.name, fallback.name)
    );
    assert!(
        families
            .iter()
            .flat_map(|family| &family.variables)
            .any(
                |(name, value)| Some(name.as_str()) == primary.css_variable()
                    && value == &origin.css_family
            )
    );
}

#[test]
fn resolving_a_warmed_fallback_as_primary_resets_its_chain_identity() {
    let mut fonts = registry();
    fonts.set_fallbacks(["Fixture Mono"]);
    let first = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let _ = first.css_variable();
    fonts.set_fallbacks(["Arrows"]);
    let warmed = fonts
        .resolve("Fixture Mono", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let mut clean = registry();
    clean.set_fallbacks(["Arrows"]);
    let expected = clean
        .resolve("Fixture Mono", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_eq!(warmed.css_variable(), expected.css_variable());
    clean.set_fallbacks(std::iter::empty::<String>());
    let no_chain = clean
        .resolve("Fixture Mono", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_ne!(warmed.css_variable(), no_chain.css_variable());
}

#[test]
fn variable_faces_embed_the_default_axes_and_keep_exact_tie_metrics() {
    let mut fonts = FontRegistry::new();
    fonts
        .register(
            "Variable",
            include_bytes!("fixtures/Inter-DefaultAxes.ttf").to_vec(),
            FontWeight::Bold,
            FontStyle::Normal,
        )
        .unwrap();
    let face = fonts
        .resolve("Variable", FontWeight::Bold, FontStyle::Normal)
        .unwrap();
    let families = embed_runs(&[Run {
        text: "Hamburgefontsiv",
        face: &face,
    }])
    .unwrap();
    assert!(families[0].css.contains("font-variation-settings:"));
    assert!(families[0].css.contains("\"wght\" 400"));
    assert!(families[0].css.contains("\"opsz\" 14"));
    assert_eq!(text_box(&face, 16.0).unwrap().ascent, 16.0);
}

#[test]
fn cff_line_metrics_keep_their_own_fractional_tie_precision() {
    let mut fonts = FontRegistry::new();
    fonts
        .register(
            "Code",
            include_bytes!("fixtures/SourceCodePro-Regular.otf").to_vec(),
            FontWeight::Normal,
            FontStyle::Normal,
        )
        .unwrap();
    let face = fonts
        .resolve("Code", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_eq!(text_box(&face, 62.5).unwrap().ascent, 62.0);
    assert!(measure_box(&face, "jf AVATAR", 16.0).unwrap().width() > 0.0);
}

#[test]
fn browser_line_metrics_round_the_font_size_before_scaling() {
    let fonts = registry();
    let face = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_eq!(text_box(&face, 165.79).unwrap().ascent, 157.0);
}

#[test]
fn entity_placeholders_use_only_registered_faces_for_measurement() {
    let mut fonts = registry();
    fonts.set_fallbacks(["Arrows", "Emoji"]);
    let mono = fonts
        .resolve("Fixture Mono", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let sans = fonts
        .resolve("Fixture Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let encoded = "using ﬂ°lt¶ßbrﬂ°gt¶ß";
    let decoded = "using <br>";
    let missing = FontRegistry::missing_glyphs(&mono, encoded);
    assert_eq!(
        missing
            .iter()
            .map(|item| item.character)
            .collect::<Vec<_>>(),
        vec!['ﬂ']
    );
    assert!(FontRegistry::missing_glyphs(&sans, encoded).is_empty());
    assert!(FontRegistry::missing_glyphs(&mono, decoded).is_empty());
    let runs = fallback_runs(Run {
        text: encoded,
        face: &mono,
    });
    assert_eq!(runs.len(), 1);
    assert!(std::ptr::eq(runs[0].face, mono.as_ref()));
}
