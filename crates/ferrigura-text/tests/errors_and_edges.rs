//! Public error formatting, invalid-face contracts, and legacy kern / outline table edge cases.

use std::error::Error as _;

use ferrigura_text::embed::with_font_output;
use ferrigura_text::{
    Extent, FontFamily, FontRegistry, FontSource, FontStyle, FontWeight, Run, SubsetCache,
    TextError, Word, checked_fallback_runs, cut_font, embed_runs, face, fit_line,
    fit_line_keeping_words, font_metrics, measure, measure_box, measure_data, measure_line,
    measure_words, missing_glyph_positions, notdef_font_css, split_line_to_fit_width,
    split_word_to_fit_width, text_box, with_subset_cache, wrap_line,
};
use read_fonts::types::Tag;
use read_fonts::{FontRef, TableProvider};
use write_fonts::FontBuilder;

const SANS: &[u8] = include_bytes!("fixtures/defaults/fonts/LexicaUltralegible-Regular.ttf");
const ARROWS: &[u8] = include_bytes!("fixtures/defaults/fonts/NotoSansMath-Regular-Arrows.ttf");
const CFF: &[u8] = include_bytes!("fixtures/SourceCodePro-Regular.otf");
const CFF2: &[u8] = include_bytes!("fixtures/FerriguraCff2Fixture-Regular.otf");

fn rebuild_font_with_table(source_bytes: &[u8], tag: Tag, bytes: Vec<u8>) -> Vec<u8> {
    let source = FontRef::new(source_bytes).expect("fixture parses");
    let mut builder = FontBuilder::new();
    builder.add_raw(tag, bytes).copy_missing_tables(source);
    builder.build()
}

fn rebuild_with_table(tag: Tag, bytes: Vec<u8>) -> Vec<u8> {
    rebuild_font_with_table(SANS, tag, bytes)
}

fn rebuild_with_notdef_glyf(notdef_glyf: Vec<u8>) -> Vec<u8> {
    let source = FontRef::new(SANS).expect("fixture parses");
    let head = source.head().expect("head");
    let is_long = head.index_to_loc_format() == 1;
    let orig_loca = source
        .table_data(Tag::new(b"loca"))
        .expect("loca")
        .as_bytes();
    let orig_glyf = source
        .table_data(Tag::new(b"glyf"))
        .expect("glyf")
        .as_bytes();

    // Pad new glyph-0 outline to 4-byte boundary and prepend before original glyf table.
    let mut padded = notdef_glyf;
    while !padded.len().is_multiple_of(4) {
        padded.push(0);
    }
    let shift = padded.len() as u32;
    let mut new_glyf = padded;
    new_glyf.extend_from_slice(orig_glyf);

    let mut new_loca = Vec::with_capacity(orig_loca.len());
    if is_long {
        new_loca.extend_from_slice(&0_u32.to_be_bytes());
        for &chunk in orig_loca.as_chunks::<4>().0.iter().skip(1) {
            let off = u32::from_be_bytes(chunk);
            new_loca.extend_from_slice(&(off + shift).to_be_bytes());
        }
    } else {
        // Switch head.index_to_loc_format to long (1) so large glyf offsets always fit.
        let mut head_bytes = source
            .table_data(Tag::new(b"head"))
            .expect("head")
            .as_bytes()
            .to_vec();
        head_bytes[50..52].copy_from_slice(&1_i16.to_be_bytes());
        new_loca.extend_from_slice(&0_u32.to_be_bytes());
        for &chunk in orig_loca.as_chunks::<2>().0.iter().skip(1) {
            let off = u32::from(u16::from_be_bytes(chunk)) * 2;
            new_loca.extend_from_slice(&(off + shift).to_be_bytes());
        }
        let mut builder = FontBuilder::new();
        builder
            .add_raw(Tag::new(b"head"), head_bytes)
            .add_raw(Tag::new(b"loca"), new_loca)
            .add_raw(Tag::new(b"glyf"), new_glyf)
            .copy_missing_tables(source);
        return builder.build();
    }

    let mut builder = FontBuilder::new();
    builder
        .add_raw(Tag::new(b"loca"), new_loca)
        .add_raw(Tag::new(b"glyf"), new_glyf)
        .copy_missing_tables(source);
    builder.build()
}

fn rebuild_without_tables(drop: &[Tag]) -> Vec<u8> {
    let source = FontRef::new(SANS).expect("fixture parses");
    let mut builder = FontBuilder::new();
    for record in source.table_directory.table_records() {
        let tag = record.tag();
        if drop.contains(&tag) {
            continue;
        }
        if let Some(data) = source.table_data(tag) {
            builder.add_raw(tag, data.as_bytes().to_vec());
        }
    }
    builder.build()
}

#[test]
fn text_error_display_and_source_cover_every_variant() {
    let variants = [
        (TextError::InvalidFont, "does not parse"),
        (TextError::Registration("bad face".into()), "bad face"),
        (
            TextError::MissingGlyph {
                sequence: "e\u{0301}".into(),
                family: "Sans".into(),
                byte_offset: 3,
            },
            "U+0065 U+0301",
        ),
        (TextError::MissingLineMetrics, "no line metrics"),
        (
            TextError::Shape("bad run".into()),
            "shaping failed: bad run",
        ),
        (
            TextError::Subset("subset err".into()),
            "subsetting failed: subset err",
        ),
        (TextError::NewlineInLine, "does not support newlines"),
    ];
    for (err, expected) in variants {
        assert!(err.to_string().contains(expected), "{err:?} -> {err}");
        assert!(err.source().is_none());
    }

    let positioned = TextError::Label {
        label: "A".into(),
        position: Some((4, 9)),
        source: Box::new(TextError::InvalidFont),
    };
    assert_eq!(
        positioned.to_string(),
        "possible label at 4:9: the font data does not parse"
    );
    assert!(positioned.source().is_some());

    let unpositioned = TextError::Label {
        label: "A".into(),
        position: None,
        source: Box::new(TextError::MissingLineMetrics),
    };
    assert_eq!(unpositioned.to_string(), "the font has no line metrics");
    assert!(unpositioned.source().is_some());
}

#[test]
fn unresolved_registered_face_and_empty_box_match_documented_behavior() {
    let invalid = face(
        FontFamily::Registered,
        FontWeight::Normal,
        FontStyle::Normal,
    );
    let debug = format!("{invalid:?}");
    assert!(
        debug.contains("Face") && debug.contains("Registered"),
        "{debug}"
    );
    assert_eq!(font_metrics(invalid, 16.0), Err(TextError::InvalidFont));
    assert_eq!(
        ferrigura_text::measure::tabular_width(invalid, "123", 16.0),
        Err(TextError::InvalidFont)
    );
    assert_eq!(text_box(invalid, 16.0), Err(TextError::InvalidFont));
    assert_eq!(
        measure_box(invalid, "hello", 16.0),
        Err(TextError::InvalidFont)
    );

    // Empty text produces an empty horizontal box without reading outlines.
    let mut registry = FontRegistry::new();
    registry
        .register("Sans", SANS.to_vec(), FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let sans = registry
        .resolve("Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_eq!(measure_box(&sans, "", 16.0).unwrap(), Extent::default());
}

#[test]
fn legacy_kern_validation_rejects_unsupported_formats_and_drops_empty_subset_tables() {
    // 1. Truncated kern header -> InvalidFont.
    let mut reg = FontRegistry::new();
    let truncated = rebuild_with_table(Tag::new(b"kern"), vec![0, 0]);
    assert_eq!(
        reg.register("Trunc", truncated, FontWeight::Normal, FontStyle::Normal),
        Err(TextError::InvalidFont)
    );

    // 2. AAT version 1.0 kern tables (empty and with a subtable) -> Registration unsupported error.
    let mut aat_empty = Vec::new();
    aat_empty.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    aat_empty.extend_from_slice(&0_u32.to_be_bytes());
    let aat = rebuild_with_table(Tag::new(b"kern"), aat_empty);
    assert!(matches!(
        reg.register("AatEmpty", aat, FontWeight::Normal, FontStyle::Normal),
        Err(TextError::Registration(msg)) if msg.contains("format-0")
    ));

    let mut aat_sub = Vec::new();
    aat_sub.extend_from_slice(&0x0001_0000_u32.to_be_bytes()); // version 1.0
    aat_sub.extend_from_slice(&1_u32.to_be_bytes()); // nTables = 1
    aat_sub.extend_from_slice(&16_u32.to_be_bytes()); // subtable length = 16
    aat_sub.extend_from_slice(&0_u16.to_be_bytes()); // coverage (format 0)
    aat_sub.extend_from_slice(&0_u16.to_be_bytes()); // tupleIndex
    aat_sub.extend_from_slice(&[0u8; 8]); // format-0 header (0 pairs)
    let aat_with_sub = rebuild_with_table(Tag::new(b"kern"), aat_sub);
    assert!(matches!(
        reg.register("AatSub", aat_with_sub, FontWeight::Normal, FontStyle::Normal),
        Err(TextError::Registration(msg)) if msg.contains("format-0")
    ));

    // 3. OpenType kern with a truncated subtable header -> InvalidFont.
    let ot_truncated_sub = rebuild_with_table(Tag::new(b"kern"), vec![0, 0, 0, 1, 0, 0]);
    assert_eq!(
        reg.register(
            "TruncSub",
            ot_truncated_sub,
            FontWeight::Normal,
            FontStyle::Normal
        ),
        Err(TextError::InvalidFont)
    );

    // 4. OpenType kern with a corrupt format-2 subtable -> InvalidFont, and a valid format-2
    // subtable -> Registration unsupported error.
    let mut format2_bad = vec![0, 0, 0, 1];
    format2_bad.extend_from_slice(&0_u16.to_be_bytes());
    format2_bad.extend_from_slice(&10_u16.to_be_bytes());
    format2_bad.extend_from_slice(&0x0201_u16.to_be_bytes());
    format2_bad.extend_from_slice(&[0u8; 4]);
    let f2_bad_font = rebuild_with_table(Tag::new(b"kern"), format2_bad);
    assert_eq!(
        reg.register(
            "Fmt2Bad",
            f2_bad_font,
            FontWeight::Normal,
            FontStyle::Normal
        ),
        Err(TextError::InvalidFont)
    );

    // Valid OpenType format-2 subtable: 6-byte header + 8-byte format-2 header + two 4-byte class
    // tables + 2-byte array = 24 bytes total.
    let mut format2 = vec![0, 0, 0, 1]; // version=0, nTables=1
    for v in [
        0_u16,  // subtable version
        24,     // length
        0x0201, // coverage (format 2, horizontal)
        2,      // rowWidth
        14,     // leftClassOffset (from subtable start)
        18,     // rightClassOffset
        22,     // arrayOffset
        0, 0, // left class table: firstGlyph=0, nGlyphs=0
        0, 0, // right class table: firstGlyph=0, nGlyphs=0
        0, // array entry
    ] {
        format2.extend_from_slice(&v.to_be_bytes());
    }
    let f2_font = rebuild_with_table(Tag::new(b"kern"), format2);
    assert!(matches!(
        reg.register("Fmt2", f2_font, FontWeight::Normal, FontStyle::Normal),
        Err(TextError::Registration(msg)) if msg.contains("format-0")
    ));

    // 5. Valid OpenType format-0 kern table with one pair whose glyphs are omitted from a subset.
    let source = FontRef::new(SANS).unwrap();
    let cmap = source.cmap().unwrap();
    let g_a = cmap.map_codepoint('A').unwrap().to_u32() as u16;
    let g_v = cmap.map_codepoint('V').unwrap().to_u32() as u16;
    let mut format0 = vec![0, 0, 0, 1]; // version=0, nTables=1
    // subtable header: version=0, length=20 (14 + 1*6), coverage=1 (format 0, horizontal)
    for v in [0_u16, 20, 1, 1, 6, 0, 0] {
        format0.extend_from_slice(&v.to_be_bytes());
    }
    format0.extend_from_slice(&g_a.to_be_bytes());
    format0.extend_from_slice(&g_v.to_be_bytes());
    format0.extend_from_slice(&(-50_i16).to_be_bytes());
    let kern_font = rebuild_with_table(Tag::new(b"kern"), format0);
    reg.register("Kerned", kern_font, FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let kerned = reg
        .resolve("Kerned", FontWeight::Normal, FontStyle::Normal)
        .unwrap();

    // Subset containing only "B" has no matching kern pairs, so kern::restore returns the plain subset.
    let no_pairs = embed_runs(&[Run {
        text: "B",
        face: &kerned,
    }])
    .unwrap();
    assert_eq!(no_pairs.len(), 1);
    let kept_pairs = embed_runs(&[Run {
        text: "AV",
        face: &kerned,
    }])
    .unwrap();
    assert_eq!(kept_pairs.len(), 1);
    assert_ne!(no_pairs[0].name, kept_pairs[0].name);
}

#[test]
fn font_without_outlines_or_line_metrics_reports_typed_errors() {
    // Strip glyf/loca: shaper still parses hmtx/cmap, while outline bbox reports InvalidFont.
    let no_outlines = rebuild_without_tables(&[Tag::new(b"glyf"), Tag::new(b"loca")]);
    let mut reg = FontRegistry::new();
    reg.register(
        "NoOutlines",
        no_outlines,
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let face_no_outlines = reg
        .resolve("NoOutlines", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_eq!(
        measure_box(&face_no_outlines, "A", 16.0),
        Err(TextError::InvalidFont)
    );

    // Strip both hhea and OS/2 so the font has no horizontal line metrics.
    let no_metrics = rebuild_without_tables(&[Tag::new(b"hhea"), Tag::new(b"OS/2")]);
    reg.register(
        "NoMetrics",
        no_metrics,
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let face_no_metrics = reg
        .resolve("NoMetrics", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_eq!(
        font_metrics(&face_no_metrics, 16.0),
        Err(TextError::MissingLineMetrics)
    );
    assert_eq!(
        text_box(&face_no_metrics, 16.0),
        Err(TextError::MissingLineMetrics)
    );
    // Missing both hhea and OS/2 also propagates MissingLineMetrics from notdef_font_css.
    assert_eq!(
        notdef_font_css(&face_no_metrics),
        Err(TextError::MissingLineMetrics)
    );
}

#[test]
fn corrupt_truetype_loca_and_cff_outlines_report_invalid_font() {
    // 1. Corrupt TrueType loca offset for glyph 'A' so start > end -> loca.get_glyf fails.
    let source = FontRef::new(SANS).unwrap();
    let gid = source.cmap().unwrap().map_codepoint('A').unwrap().to_u32() as usize;
    let is_long = source.head().unwrap().index_to_loc_format() == 1;
    let mut loca = source
        .table_data(Tag::new(b"loca"))
        .unwrap()
        .as_bytes()
        .to_vec();
    if is_long {
        loca[gid * 4..(gid + 1) * 4].copy_from_slice(&u32::MAX.to_be_bytes());
        loca[(gid + 1) * 4..(gid + 2) * 4].copy_from_slice(&0_u32.to_be_bytes());
    } else {
        loca[gid * 2..(gid + 1) * 2].copy_from_slice(&u16::MAX.to_be_bytes());
        loca[(gid + 1) * 2..(gid + 2) * 2].copy_from_slice(&0_u16.to_be_bytes());
    }
    let bad_loca_font = rebuild_with_table(Tag::new(b"loca"), loca);
    let mut reg = FontRegistry::new();
    reg.register(
        "BadLoca",
        bad_loca_font,
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let bad_loca = reg
        .resolve("BadLoca", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    // The size decides how the box reads the outlines, but not that it has to.
    for size in [16.0, 1e-12, 1e15] {
        assert_eq!(
            measure_box(&bad_loca, "A", size),
            Err(TextError::InvalidFont),
            "{size}"
        );
    }

    // 2. Corrupt CFF2 CharStrings offset for glyph 'A' so font.cff2().is_ok() (PostScript path)
    // while extents_exact returns None -> InvalidFont.
    let cff2_source = FontRef::new(CFF2).unwrap();
    let gid_a = cff2_source
        .cmap()
        .unwrap()
        .map_codepoint('A')
        .unwrap()
        .to_u32() as usize;
    let mut cff2_bytes = cff2_source
        .table_data(Tag::new(b"CFF2"))
        .unwrap()
        .as_bytes()
        .to_vec();
    // In FerriguraCff2Fixture-Regular.otf, CharStrings INDEX starts at 0x0cfd with off_size = 2.
    let cs_off = 0x0cfd_usize;
    let off_start = cs_off + 5 + gid_a * 2;
    cff2_bytes[off_start..off_start + 2].copy_from_slice(&u16::MAX.to_be_bytes());
    let bad_cff2 = rebuild_font_with_table(CFF2, Tag::new(b"CFF2"), cff2_bytes);
    assert!(FontRef::new(&bad_cff2).unwrap().cff2().is_ok());
    reg.register("BadCff2", bad_cff2, FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let bad_cff2_face = reg
        .resolve("BadCff2", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_eq!(
        measure_box(&bad_cff2_face, "A", 16.0),
        Err(TextError::InvalidFont)
    );
}

#[test]
fn measure_and_fallback_propagate_invalid_face_and_mid_run_errors() {
    let invalid = face(
        FontFamily::Registered,
        FontWeight::Normal,
        FontStyle::Normal,
    );
    assert_eq!(measure(invalid, "hi", 16.0), Err(TextError::InvalidFont));
    assert_eq!(
        measure_line(
            &[Run {
                text: "hi",
                face: invalid
            }],
            16.0
        ),
        Err(TextError::InvalidFont)
    );
    assert_eq!(
        checked_fallback_runs(
            Run {
                text: "hi",
                face: invalid
            },
            "Registered"
        )
        .unwrap_err(),
        TextError::InvalidFont
    );
    assert_eq!(
        measure_data(b"not a font", "hi", 16.0),
        Err(TextError::InvalidFont)
    );

    // Mid-run fallback error: first stretch ("A") is in NoOutlines, second ("\u{2192}") falls back
    // to Arrows, so measure_box fails during the first stretch before visiting the second.
    let no_outlines = rebuild_without_tables(&[Tag::new(b"glyf"), Tag::new(b"loca")]);
    let mut reg = FontRegistry::new();
    reg.register("NoOut", no_outlines, FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    reg.register(
        "Arr",
        ARROWS.to_vec(),
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    reg.set_fallbacks(["Arr"]);
    let primary = reg
        .resolve("NoOut", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_eq!(
        measure_box(&primary, "A\u{2192}", 16.0),
        Err(TextError::InvalidFont)
    );
}

#[test]
fn wrapping_handles_keep_words_trailing_spaces_empty_words_and_errors() {
    let invalid = face(
        FontFamily::Registered,
        FontWeight::Normal,
        FontStyle::Normal,
    );
    let invalid_word = Word::new("abc", invalid);
    assert_eq!(
        measure_words(std::slice::from_ref(&invalid_word), 16.0, str::to_owned),
        Err(TextError::InvalidFont)
    );
    assert_eq!(
        wrap_line("abc def", invalid, 16.0, 40.0),
        Err(TextError::InvalidFont)
    );

    let mut reg = FontRegistry::new();
    reg.register("Sans", SANS.to_vec(), FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let sans = reg
        .resolve("Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let w = |text: &str| Word::new(text.to_owned(), &sans);

    // fit_line_keeping_words: line that already fits stays intact.
    let short = [w("hi")];
    let kept_short = fit_line_keeping_words(&short, |_| Ok(true), |_| Ok(false)).unwrap();
    assert_eq!(kept_short.len(), 1);
    assert_eq!(kept_short[0][0].text, "hi");

    // fit_line_keeping_words: oversized word accepted by `whole` stays unsplit; rejected word splits.
    let line = [w("ok"), w("keepwhole"), w("splitmeplease")];
    let wrapped = fit_line_keeping_words(
        &line,
        |words| Ok(words.iter().map(|x| x.text.chars().count()).sum::<usize>() <= 5),
        |words| Ok(words.len() == 1 && words[0].text == "keepwhole"),
    )
    .unwrap();
    let rows: Vec<String> = wrapped
        .iter()
        .map(|row| row.iter().map(|x| x.text.as_str()).collect())
        .collect();
    assert_eq!(rows, vec!["ok", "keepwhole", "split", "meple", "ase"]);

    // Trailing single-space joiner word at the end of a line.
    let trailing_space = [w("alpha"), w(" ")];
    let wrapped = split_line_to_fit_width(&trailing_space, &mut |words| {
        Ok(words.iter().map(|x| x.text.chars().count()).sum::<usize>() <= 5)
    })
    .unwrap();
    assert_eq!(wrapped.len(), 2);
    assert_eq!(wrapped[0][0].text, "alpha");
    assert_eq!(wrapped[1][0].text, " ");

    // Oversized word whose unconsumed remainder is a single space becomes a split joiner.
    let trailing_in_word = [w("abcdef "), w("z")];
    let wrapped = split_line_to_fit_width(&trailing_in_word, &mut |words| {
        Ok(words.iter().map(|x| x.text.chars().count()).sum::<usize>() <= 6)
    })
    .unwrap();
    let rows: Vec<String> = wrapped
        .iter()
        .map(|row| row.iter().map(|x| x.text.as_str()).collect())
        .collect();
    assert_eq!(rows, vec!["abcdef", " z"]);

    // Empty word rejected by `fits` on an empty line is dropped without splitting.
    let empty_rejected = split_line_to_fit_width(&[w("")], &mut |_| Ok(false)).unwrap();
    assert!(empty_rejected.is_empty());

    // Error propagation from `fits` and `whole` at every decision point.
    assert_eq!(
        split_word_to_fit_width(&w("ab"), &mut |_| Err(TextError::InvalidFont)).unwrap_err(),
        TextError::InvalidFont
    );
    assert_eq!(
        fit_line(&[w("ab")], |_| Err(TextError::InvalidFont)).unwrap_err(),
        TextError::InvalidFont
    );
    assert_eq!(
        fit_line_keeping_words(&[w("ab")], |_| Err(TextError::InvalidFont), |_| Ok(true))
            .unwrap_err(),
        TextError::InvalidFont
    );

    // Fail on main-loop `fits`, `whole`, first-part `fit_word_prefix`, and suffix `fit_word_prefix`.
    assert_eq!(
        split_line_to_fit_width(&[w("ab")], &mut |_| Err(TextError::InvalidFont)).unwrap_err(),
        TextError::InvalidFont
    );
    assert_eq!(
        fit_line_keeping_words(
            &[w("abcdef")],
            |_| Ok(false),
            |_| Err(TextError::InvalidFont),
        )
        .unwrap_err(),
        TextError::InvalidFont
    );
    let mut call = 0usize;
    assert_eq!(
        split_line_to_fit_width(&[w("abcdef")], &mut |_| {
            call += 1;
            if call == 1 {
                Ok(false)
            } else {
                Err(TextError::InvalidFont)
            }
        })
        .unwrap_err(),
        TextError::InvalidFont
    );
    let mut call = 0usize;
    assert_eq!(
        split_line_to_fit_width(&[w("abcdef")], &mut |words| {
            call += 1;
            match call {
                1 => Ok(false),                                  // whole word fails
                2..=4 => Ok(words[0].text.chars().count() <= 2), // first_part = "ab"
                _ => Err(TextError::InvalidFont),                // suffix split fails
            }
        })
        .unwrap_err(),
        TextError::InvalidFont
    );
}

#[test]
fn missing_glyph_positions_and_notdef_font_cover_fast_paths_curves_and_errors() {
    let invalid = face(
        FontFamily::Registered,
        FontWeight::Normal,
        FontStyle::Normal,
    );
    assert_eq!(
        missing_glyph_positions(Run {
            text: "\u{00e9}",
            face: invalid,
        }),
        Err(TextError::InvalidFont)
    );
    assert_eq!(notdef_font_css(invalid), Err(TextError::InvalidFont));

    // ASCII fast-path on default Sans and Mono faces (without even needing to load bytes).
    let default_sans = face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal);
    let default_mono = face(FontFamily::Mono, FontWeight::Normal, FontStyle::Normal);
    assert!(
        missing_glyph_positions(Run {
            text: "ASCII 123",
            face: default_sans,
        })
        .unwrap()
        .is_empty()
    );
    assert!(
        missing_glyph_positions(Run {
            text: "code()",
            face: default_mono,
        })
        .unwrap()
        .is_empty()
    );

    let mut reg = FontRegistry::new();
    reg.register("Sans", SANS.to_vec(), FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let sans = reg
        .resolve("Sans", FontWeight::Normal, FontStyle::Normal)
        .unwrap();

    // Non-ASCII fully covered stretch has no uncovered characters.
    assert!(
        missing_glyph_positions(Run {
            text: "\u{00e9}",
            face: &sans,
        })
        .unwrap()
        .is_empty()
    );

    // Mixed covered and uncovered graphemes skip covered clusters (`count == 0`).
    assert_eq!(
        missing_glyph_positions(Run {
            text: "A\u{0905}B",
            face: &sans,
        })
        .unwrap(),
        vec![(1, '\u{0905}')]
    );

    // A precomposed character not in the font's cmap that canonically decomposes to covered glyphs
    // in the same grapheme as an uncovered combining mark is skipped while the mark is reported.
    let source = FontRef::new(SANS).unwrap();
    let cmap = source.cmap().unwrap();
    let decomposable = ('\u{00C0}'..='\u{1FFF}')
        .find(|&ch| {
            cmap.map_codepoint(ch).is_none()
                && missing_glyph_positions(Run {
                    text: ch.encode_utf8(&mut [0; 4]),
                    face: &sans,
                })
                .unwrap()
                .is_empty()
        })
        .expect("Lexica has a decomposable Latin character outside its cmap");
    let combined = format!("{decomposable}\u{093c}");
    let reported = missing_glyph_positions(Run {
        text: &combined,
        face: &sans,
    })
    .unwrap();
    assert_eq!(reported, vec![(decomposable.len_utf8(), '\u{093c}')]);

    // 1. Font without glyf/loca yields an empty-outline display font.
    let no_outlines = rebuild_without_tables(&[Tag::new(b"glyf"), Tag::new(b"loca")]);
    reg.register("NoOut", no_outlines, FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let no_out = reg
        .resolve("NoOut", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let (name, css) = notdef_font_css(&no_out).unwrap();
    assert!(name.starts_with("fg-notdef-") && css.contains("U+E000"));

    // 2. Font with zeroed hhea ascender/descender falls back to font_metrics (OS/2), and a font
    // without OS/2 or name tables still builds a valid display font.
    let mut zero_hhea = source
        .table_data(Tag::new(b"hhea"))
        .unwrap()
        .as_bytes()
        .to_vec();
    zero_hhea[4..8].fill(0); // ascender = 0, descender = 0
    let zero_hhea_font = rebuild_with_table(Tag::new(b"hhea"), zero_hhea);
    reg.register(
        "ZeroHhea",
        zero_hhea_font,
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let zero_hhea_face = reg
        .resolve("ZeroHhea", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert!(notdef_font_css(&zero_hhea_face).is_ok());

    let no_os2_name = rebuild_without_tables(&[Tag::new(b"OS/2"), Tag::new(b"name")]);
    reg.register(
        "NoOs2Name",
        no_os2_name,
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let no_os2_name_face = reg
        .resolve("NoOs2Name", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert!(notdef_font_css(&no_os2_name_face).is_ok());

    // 3. TrueType .notdef with a quadratic Bezier contour (`QuadTo`).
    // Simple glyph: 1 contour, 3 points: (0,0) on-curve, (200,400) off-curve, (400,0) on-curve.
    let mut quad_glyf = Vec::new();
    for v in [1_i16, 0, 0, 400, 400] {
        quad_glyf.extend_from_slice(&v.to_be_bytes());
    }
    quad_glyf.extend_from_slice(&2_u16.to_be_bytes()); // endPtsOfContours[0] = 2
    quad_glyf.extend_from_slice(&0_u16.to_be_bytes()); // instructionLength = 0
    // flags: pt0 on-curve (0x01), pt1 off-curve (0x00), pt2 on-curve (0x01) — 2-byte signed deltas
    quad_glyf.extend_from_slice(&[0x01, 0x00, 0x01]);
    // x deltas: 0, +200, +200
    for dx in [0_i16, 200, 200] {
        quad_glyf.extend_from_slice(&dx.to_be_bytes());
    }
    // y deltas: 0, +400, -400
    for dy in [0_i16, 400, -400] {
        quad_glyf.extend_from_slice(&dy.to_be_bytes());
    }
    let quad_font = rebuild_with_notdef_glyf(quad_glyf);
    reg.register(
        "QuadNotdef",
        quad_font,
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let quad_face = reg
        .resolve("QuadNotdef", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert!(notdef_font_css(&quad_face).is_ok());

    // 4. CFF2 .notdef pointing to glyph 'O's cubic charstring exercises CurveTo -> quad conversion.
    let cff2_source = FontRef::new(CFF2).unwrap();
    let gid_o = cff2_source
        .cmap()
        .unwrap()
        .map_codepoint('O')
        .unwrap()
        .to_u32() as usize;
    let mut cff2_bytes = cff2_source
        .table_data(Tag::new(b"CFF2"))
        .unwrap()
        .as_bytes()
        .to_vec();
    let cs_off = 0x0cfd_usize;
    let o_off_pos = cs_off + 5 + gid_o * 2;
    let o_pair = [
        cff2_bytes[o_off_pos],
        cff2_bytes[o_off_pos + 1],
        cff2_bytes[o_off_pos + 2],
        cff2_bytes[o_off_pos + 3],
    ];
    cff2_bytes[cs_off + 5..cs_off + 9].copy_from_slice(&o_pair);
    let cubic_cff2 = rebuild_font_with_table(CFF2, Tag::new(b"CFF2"), cff2_bytes);
    reg.register("Cff", CFF.to_vec(), FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    reg.register(
        "CubicCff2",
        cubic_cff2,
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let cff_face = reg
        .resolve("Cff", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let cubic_cff2_face = reg
        .resolve("CubicCff2", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert!(notdef_font_css(&cff_face).is_ok());
    assert!(notdef_font_css(&cubic_cff2_face).is_ok());

    // 5. Corrupt .notdef glyf outline triggers outline.draw -> TextError::Subset.
    let mut corrupt_glyf = Vec::new();
    for v in [1_i16, 0, 0, 100, 100] {
        corrupt_glyf.extend_from_slice(&v.to_be_bytes());
    }
    corrupt_glyf.extend_from_slice(&50_u16.to_be_bytes()); // claims 51 points, provides none
    corrupt_glyf.extend_from_slice(&0_u16.to_be_bytes());
    let corrupt_font = rebuild_with_notdef_glyf(corrupt_glyf);
    reg.register(
        "BadNotdef",
        corrupt_font,
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let bad_notdef = reg
        .resolve("BadNotdef", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert!(matches!(
        notdef_font_css(&bad_notdef),
        Err(TextError::Subset(_))
    ));

    // 6. .notdef with 65,536 distinct points exceeds the TrueType u16 max_points limit.
    let mut huge_glyf = Vec::with_capacity(14 + 65_536 * 2);
    for v in [1_i16, 0, 0, 1, 1] {
        huge_glyf.extend_from_slice(&v.to_be_bytes());
    }
    huge_glyf.extend_from_slice(&u16::MAX.to_be_bytes()); // 65,536 points
    huge_glyf.extend_from_slice(&0_u16.to_be_bytes());
    for i in 0..65_536_usize {
        // Alternate x = +1 (flag 0x33) and x = -1 (flag 0x23), dy = 0 (y-same = 0x20), on-curve.
        huge_glyf.push(if i % 2 == 0 { 0x33 } else { 0x23 });
    }
    huge_glyf.resize(huge_glyf.len() + 65_536, 1); // all short x deltas = 1
    let huge_font = rebuild_with_notdef_glyf(huge_glyf);
    reg.register(
        "HugeNotdef",
        huge_font,
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let huge_notdef = reg
        .resolve("HugeNotdef", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert!(matches!(
        notdef_font_css(&huge_notdef),
        Err(TextError::Subset(_))
    ));
}

#[test]
fn embed_handles_external_sources_errors_oversized_subsets_and_fvar_edges() {
    use std::sync::Arc;

    let invalid = face(
        FontFamily::Registered,
        FontWeight::Normal,
        FontStyle::Normal,
    );
    assert_eq!(
        embed_runs(&[Run {
            text: "A",
            face: invalid,
        }]),
        Err(TextError::InvalidFont)
    );
    let cache = Arc::new(SubsetCache::default());
    assert!(format!("{cache:?}").contains("SubsetCache"));
    with_subset_cache(&cache, || {
        assert_eq!(
            embed_runs(&[Run {
                text: "A",
                face: invalid,
            }]),
            Err(TextError::InvalidFont)
        );
    });

    // cut_font errors: invalid font, OpenType-SVG table, and skera subset failure (truncated loca).
    assert_eq!(cut_font(b"bad", ['A']), Err(TextError::InvalidFont));
    let svg_font = rebuild_with_table(Tag::new(b"SVG "), vec![0, 0, 0, 0]);
    assert!(matches!(
        cut_font(&svg_font, ['A']),
        Err(TextError::Registration(msg)) if msg.contains("OpenType-SVG")
    ));
    let bad_loca_for_skera = rebuild_with_table(Tag::new(b"loca"), vec![0, 0]);
    assert!(matches!(
        cut_font(&bad_loca_for_skera, ['A']),
        Err(TextError::Subset(_))
    ));

    // Name-only mode with registered face + FontSource URL escaping & filtering.
    let mut reg = FontRegistry::new();
    reg.register(
        "My \"Font\"",
        SANS.to_vec(),
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let custom = reg
        .resolve(r#"My \"Font\""#, FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let sources = [
        FontSource {
            family: "My \"Font\"".into(),
            weight: 400,
            style: FontStyle::Normal,
            url: "http://insecure.example/font.woff2".into(),
        },
        FontSource {
            family: "My \"Font\"".into(),
            weight: 700,
            style: FontStyle::Normal,
            url: "https://cdn.example/bold.woff2".into(),
        },
        FontSource {
            family: "My \"Font\"".into(),
            weight: 400,
            style: FontStyle::Normal,
            url: "https://cdn.example/font.woff2?v=1#hash".into(),
        },
    ];
    let named = with_font_output(Some(&sources), || {
        embed_runs(&[Run {
            text: "Hello",
            face: &custom,
        }])
        .unwrap()
    });
    assert_eq!(named.len(), 1);
    assert!(named[0].css_family.starts_with("var(--fg-font-"));
    assert!(
        named[0]
            .css
            .contains("https://cdn.example/font.woff2?v=1#hash")
    );
    assert!(named[0].css.contains("\\22 "));
    assert!(!named[0].variables.is_empty());

    // fvar edge cases: truncated header, truncated axes, 0 axes, escaped tag chars, non-printable tag.
    let build_fvar = |axes: &[([u8; 4], i32)]| -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&1_u16.to_be_bytes()); // majorVersion
        out.extend_from_slice(&0_u16.to_be_bytes()); // minorVersion
        out.extend_from_slice(&16_u16.to_be_bytes()); // axesArrayOffset
        out.extend_from_slice(&2_u16.to_be_bytes()); // reserved
        out.extend_from_slice(&(axes.len() as u16).to_be_bytes()); // axisCount
        out.extend_from_slice(&20_u16.to_be_bytes()); // axisSize
        out.extend_from_slice(&0_u16.to_be_bytes()); // instanceCount
        out.extend_from_slice(&4_u16.to_be_bytes()); // instanceSize
        for &(tag, default_fixed) in axes {
            out.extend_from_slice(&tag);
            out.extend_from_slice(&default_fixed.to_be_bytes()); // min
            out.extend_from_slice(&default_fixed.to_be_bytes()); // default
            out.extend_from_slice(&default_fixed.to_be_bytes()); // max
            out.extend_from_slice(&0_u16.to_be_bytes()); // flags
            out.extend_from_slice(&256_u16.to_be_bytes()); // nameId
        }
        out
    };

    for (name, fvar_bytes, expect_ok, expect_css) in [
        ("FvarTrunc", vec![0, 1, 0, 0], false, None),
        (
            "FvarBadOffset",
            {
                let mut f = build_fvar(&[]);
                f[4..6].copy_from_slice(&100_u16.to_be_bytes()); // axesArrayOffset past table end
                f
            },
            false,
            None,
        ),
        ("FvarEmpty", build_fvar(&[]), true, Some("")),
        (
            "FvarEscaped",
            build_fvar(&[(*b"w\"\\t", 400 << 16)]),
            true,
            Some("font-variation-settings:\"w\\22 \\5c t\" 400;"),
        ),
        (
            "FvarCtrl",
            build_fvar(&[(*b"\x01ght", 400 << 16)]),
            false,
            None,
        ),
    ] {
        let font = rebuild_with_table(Tag::new(b"fvar"), fvar_bytes);
        reg.register(name, font, FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        let f = reg
            .resolve(name, FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        let res = embed_runs(&[Run {
            text: "A",
            face: &f,
        }]);
        if expect_ok {
            let embedded = res.unwrap();
            if let Some(needle) = expect_css {
                if needle.is_empty() {
                    assert!(!embedded[0].css.contains("font-variation-settings"));
                } else {
                    assert!(embedded[0].css.contains(needle), "{}", embedded[0].css);
                }
            }
        } else {
            assert_eq!(res, Err(TextError::InvalidFont), "{name}");
        }
    }

    // Oversized subset (> CACHE_BUDGET ~960 KiB) bypasses SubsetCache cleanly (`SubsetData::Uncached`).
    // Eighteen format-0 kern subtables (~60 KiB each, ~1.08 MiB total) are restored verbatim by
    // `kern::restore`, producing a valid subset larger than `CACHE_BUDGET`.
    let source = FontRef::new(SANS).unwrap();
    let cmap = source.cmap().unwrap();
    let g_a = cmap.map_codepoint('A').unwrap().to_u32() as u16;
    let g_b = cmap.map_codepoint('B').unwrap().to_u32() as u16;
    let pairs_per_subtable = 10_000_u16; // 14 + 10000*6 = 60,014 bytes (< 65535!)
    let subtables = 18_u16; // 18 * 60,014 = 1,080,252 bytes (> CACHE_BUDGET = 983,040!)
    let mut big_kern = Vec::with_capacity(4 + usize::from(subtables) * 60_014);
    big_kern.extend_from_slice(&0_u16.to_be_bytes());
    big_kern.extend_from_slice(&subtables.to_be_bytes());
    let mut one_sub = Vec::with_capacity(60_014);
    let len = 14 + pairs_per_subtable * 6;
    let power = 1_u16 << pairs_per_subtable.ilog2();
    let search_range = power * 6;
    for v in [
        0_u16,
        len,
        1,
        pairs_per_subtable,
        search_range,
        pairs_per_subtable.ilog2() as u16,
        pairs_per_subtable * 6 - search_range,
    ] {
        one_sub.extend_from_slice(&v.to_be_bytes());
    }
    for _ in 0..pairs_per_subtable {
        one_sub.extend_from_slice(&g_a.to_be_bytes());
        one_sub.extend_from_slice(&g_b.to_be_bytes());
        one_sub.extend_from_slice(&(-10_i16).to_be_bytes());
    }
    for _ in 0..subtables {
        big_kern.extend_from_slice(&one_sub);
    }
    let huge_kern_font = rebuild_with_table(Tag::new(b"kern"), big_kern);
    reg.register(
        "BigKern",
        huge_kern_font,
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let big_kern_face = reg
        .resolve("BigKern", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let big_cache = Arc::new(SubsetCache::default());
    let big_embedded = with_subset_cache(&big_cache, || {
        embed_runs(&[Run {
            text: "AB",
            face: &big_kern_face,
        }])
        .unwrap()
    });
    assert_eq!(big_embedded.len(), 1);
    assert!(big_embedded[0].css.len() > 1_000_000);
}

#[test]
fn registry_fingerprint_same_as_cached_bytes_style_fallback_escaping_and_file_limits() {
    use std::sync::Arc;

    let mut a = FontRegistry::new();
    let mut b = FontRegistry::new();
    assert!(format!("{a:?}").contains("ResolveCache"));
    assert!(a.same_as(&b));
    assert_eq!(a.fingerprint(), b.fingerprint());
    assert_eq!(a.cached_font_bytes(), 0);

    let sans_arc = Arc::new(SANS.to_vec());
    let arrows_arc = Arc::new(ARROWS.to_vec());

    // Register in opposite order; fingerprint and same_as must be order-independent.
    a.register_shared(
        "Alpha",
        Arc::clone(&sans_arc),
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    a.register_shared(
        "Alias",
        Arc::clone(&sans_arc),
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    a.register_shared(
        "OnlyItalic",
        Arc::clone(&arrows_arc),
        FontWeight::Bold,
        FontStyle::Italic,
    )
    .unwrap();
    a.set_fallbacks(["OnlyItalic"]);

    // Shared bytes between Alpha and Alias are counted once in cached_font_bytes.
    assert_eq!(
        a.cached_font_bytes(),
        sans_arc.capacity() + arrows_arc.capacity()
    );

    // Different face count / fallbacks -> same_as is false.
    assert!(!a.same_as(&b));

    b.register_shared(
        "OnlyItalic",
        Arc::clone(&arrows_arc),
        FontWeight::Bold,
        FontStyle::Italic,
    )
    .unwrap();
    b.register_shared(
        "Alias",
        Arc::clone(&sans_arc),
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    b.register_shared(
        "Alpha",
        Arc::clone(&sans_arc),
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    assert!(!a.same_as(&b)); // fallbacks differ
    b.set_fallbacks(["OnlyItalic"]);
    assert!(a.same_as(&b));
    assert_eq!(a.fingerprint(), b.fingerprint());
    let cloned = a.clone();
    assert!(a.same_as(&cloned));

    // Resolving FontStyle::Normal against an italic-only family falls back to FontStyle::Italic.
    let italic_fallback = a
        .resolve("OnlyItalic", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_eq!(italic_fallback.style(), FontStyle::Italic);

    // CSS family list escaping and trailing comma handling.
    a.register_shared(
        "My Font",
        Arc::clone(&sans_arc),
        FontWeight::Normal,
        FontStyle::Normal,
    )
    .unwrap();
    let escaped = a
        .resolve(r"My\ Font, ", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    assert_eq!(escaped.family_name(), "My Font");

    // read_font_file / register_file reject directories and files exceeding 16 MiB.
    let dir_err = a
        .register_file(
            "Dir",
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")),
            FontWeight::Normal,
            FontStyle::Normal,
        )
        .unwrap_err()
        .to_string();
    assert!(dir_err.contains("not a regular file"), "{dir_err}");

    let sparse_path = std::env::temp_dir().join(format!(
        "ferrigura-oversized-font-{}.ttf",
        std::process::id()
    ));
    {
        let file = std::fs::File::create(&sparse_path).unwrap();
        file.set_len(16 * 1024 * 1024 + 1).unwrap();
    }
    let size_err = a
        .register_file("Huge", &sparse_path, FontWeight::Normal, FontStyle::Normal)
        .unwrap_err()
        .to_string();
    let _ = std::fs::remove_file(&sparse_path);
    assert!(size_err.contains("exceeds size limit"), "{size_err}");
}
