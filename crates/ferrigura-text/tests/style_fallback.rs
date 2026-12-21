//! A styled run whose design lacks a character that another design of its family has: the
//! character is set in the nearest design of the family that has it (nearest weight, then the same
//! style, then the lighter weight) before the symbol and emoji fallbacks, and the embedded fonts
//! draw it from that design. Lexica Ultralegible Bold Italic lacks `ζ`, which the bold has; the
//! bold and the italic both lack `Ά`, which the regular has. The default mono designs cover the
//! same characters, so the mono family has no such case to test.

mod support;

use std::path::Path;

use base64::Engine;
use ferrigura_text::{
    Face, FontFamily, FontRegistry, FontStyle, FontWeight, Run, embed_runs, fallback_runs, measure,
    measure_data, missing_glyph_positions,
};
use support::{default_face, face_for};

fn sans(weight: FontWeight, style: FontStyle) -> &'static Face {
    default_face(FontFamily::Sans, weight, style)
}

fn bold_italic() -> &'static Face {
    sans(FontWeight::Bold, FontStyle::Italic)
}

/// The file names of the faces that set each stretch, with its text.
fn stretches(text: &str, face: &Face) -> Vec<(String, String)> {
    fallback_runs(Run { text, face })
        .into_iter()
        .map(|stretch| (stretch.text.to_owned(), stretch.face.file_name().to_owned()))
        .collect()
}

/// The registered family, weight and style of the faces that set each stretch, with its text.
fn designs(text: &str, face: &Face) -> Vec<(String, String)> {
    fallback_runs(Run { text, face })
        .into_iter()
        .map(|stretch| {
            (
                stretch.text.to_owned(),
                format!(
                    "{} {} {}",
                    stretch.face.family_name(),
                    stretch.face.weight().css_value(),
                    stretch.face.style().css_keyword()
                ),
            )
        })
        .collect()
}

#[test]
fn the_default_designs_lack_the_characters_these_tests_use() {
    assert!(!bold_italic().covers('ζ'));
    assert!(sans(FontWeight::Bold, FontStyle::Normal).covers('ζ'));
    assert!(sans(FontWeight::Normal, FontStyle::Italic).covers('ζ'));
    for (weight, style) in [
        (FontWeight::Bold, FontStyle::Italic),
        (FontWeight::Bold, FontStyle::Normal),
        (FontWeight::Normal, FontStyle::Italic),
    ] {
        assert!(!sans(weight, style).covers('Ά'), "{weight:?} {style:?}");
    }
    assert!(sans(FontWeight::Normal, FontStyle::Normal).covers('Ά'));
}

#[test]
fn a_bold_italic_run_borrows_from_the_bold_then_the_italic_then_the_regular() {
    assert_eq!(
        stretches("aζΆb", bold_italic()),
        [
            ("a".into(), "LexicaUltralegible-BoldItalic.ttf".into()),
            ("ζ".into(), "LexicaUltralegible-Bold.ttf".into()),
            ("Ά".into(), "LexicaUltralegible-Regular.ttf".into()),
            ("b".into(), "LexicaUltralegible-BoldItalic.ttf".into()),
        ]
    );
}

#[test]
fn bold_and_italic_runs_borrow_from_their_own_family_before_the_symbols() {
    for (weight, style, own) in [
        (FontWeight::Bold, FontStyle::Normal, "Bold"),
        (FontWeight::Normal, FontStyle::Italic, "Italic"),
    ] {
        assert_eq!(
            stretches("xΆ→", sans(weight, style)),
            [
                ("x".into(), format!("LexicaUltralegible-{own}.ttf")),
                ("Ά".into(), "LexicaUltralegible-Regular.ttf".into()),
                ("→".into(), "NotoSansMath-Regular-Arrows.ttf".into()),
            ]
        );
    }
}

#[test]
fn a_borrowed_character_is_measured_in_its_design_and_is_not_missing() {
    let text = "tζ";
    let expected = measure(bold_italic(), "t", 16.0).expect("measures")
        + measure(sans(FontWeight::Bold, FontStyle::Normal), "ζ", 16.0).expect("measures");
    assert!((measure(bold_italic(), text, 16.0).expect("measures") - expected).abs() < 1e-9);
    let run = Run {
        text,
        face: bold_italic(),
    };
    assert_eq!(missing_glyph_positions(run).expect("checks"), []);
}

/// The `src` data and the declarations of each `@font-face` rule of a CSS text.
fn font_faces(css: &str) -> Vec<(String, Vec<u8>)> {
    css.split("@font-face{")
        .skip(1)
        .map(|rule| {
            let (declarations, rest) = rule.split_once("src:url(data:font/").expect("a data URL");
            let start = rest.find("base64,").expect("base64") + "base64,".len();
            let end = rest[start..].find(')').expect("the URL ends") + start;
            let data = base64::engine::general_purpose::STANDARD
                .decode(&rest[start..end])
                .expect("base64 data");
            (declarations.to_owned(), data)
        })
        .collect()
}

#[test]
fn the_embedded_family_names_a_style_fallback_bound_to_the_requested_style() {
    let runs = [Run {
        text: "tζθζ",
        face: bold_italic(),
    }];
    let families = embed_runs(&runs).expect("embeds");
    assert_eq!(families.len(), 1, "{families:?}");
    let family = &families[0];
    let styles = format!("{}-styles", family.name);
    assert_eq!(
        family.css_family,
        format!("\"{}\", \"{styles}\"", family.name)
    );
    let rules = font_faces(&family.css);
    assert_eq!(rules.len(), 2, "{}", family.css);
    assert_eq!(
        rules[0].0,
        format!(
            "font-family:\"{}\";font-weight:700;font-style:italic;",
            family.name
        )
    );
    assert_eq!(
        rules[1].0,
        format!(
            "font-family:\"{styles}\";font-weight:700;font-style:italic;unicode-range:U+3B6,U+3B8;"
        )
    );
    // The bold design's subset draws the characters, with the bold's advances.
    let bold = sans(FontWeight::Bold, FontStyle::Normal);
    assert_eq!(
        measure_data(&rules[1].1, "ζθ", 16.0).expect("measures"),
        measure(bold, "ζθ", 16.0).expect("measures")
    );
    // The requested design's subset does not hold it.
    assert!(!rules[0].1.is_empty());
}

#[test]
fn a_label_drawn_only_in_borrowed_designs_keeps_its_own_family_first() {
    let runs = [Run {
        text: "ζ",
        face: bold_italic(),
    }];
    let families = embed_runs(&runs).expect("embeds");
    assert_eq!(families.len(), 1, "{families:?}");
    assert_eq!(
        families[0].css_family,
        format!("\"{0}\", \"{0}-styles\"", families[0].name)
    );
    assert_eq!(font_faces(&families[0].css).len(), 2);
}

#[test]
fn style_fallbacks_are_embedded_in_a_stable_order() {
    let italic = sans(FontWeight::Normal, FontStyle::Italic);
    let one = [
        Run {
            text: "ζΆ",
            face: bold_italic(),
        },
        Run {
            text: "Ά",
            face: italic,
        },
    ];
    let other = [one[1], one[0]];
    let first = embed_runs(&one).expect("embeds");
    assert_eq!(first, embed_runs(&other).expect("embeds"));
    assert_eq!(first, embed_runs(&one).expect("embeds"));
    let declarations: Vec<String> = font_faces(&first[0].css)
        .into_iter()
        .map(|(declarations, _)| declarations)
        .filter(|declarations| declarations.contains("unicode-range"))
        .collect();
    let styles = format!("{}-styles", first[0].name);
    assert_eq!(
        declarations,
        [
            format!(
                "font-family:\"{styles}\";font-weight:400;font-style:italic;unicode-range:U+386;"
            ),
            format!(
                "font-family:\"{styles}\";font-weight:700;font-style:italic;unicode-range:U+386;"
            ),
            format!(
                "font-family:\"{styles}\";font-weight:700;font-style:italic;unicode-range:U+3B6;"
            ),
        ]
    );
}

#[test]
fn a_covered_label_embeds_no_style_fallback() {
    let runs = [Run {
        text: "tζ",
        face: sans(FontWeight::Normal, FontStyle::Normal),
    }];
    let families = embed_runs(&runs).expect("embeds");
    assert_eq!(families[0].css_family, format!("\"{}\"", families[0].name));
    assert!(!families[0].css.contains("-styles"), "{}", families[0].css);
}

#[test]
fn a_registered_family_falls_back_to_its_own_designs_first() {
    // The fixture registry registers the four Lexica designs as `sans`, then the symbol fallbacks.
    let face = face_for("sans-bolditalic");
    assert_eq!(
        FontRegistry::missing_glyphs(face, "tζΆ"),
        [],
        "the family's other designs cover both"
    );
    assert_eq!(
        designs("tζΆ", face),
        [
            ("t".into(), "sans 700 italic".into()),
            ("ζ".into(), "sans 700 normal".into()),
            ("Ά".into(), "sans 400 normal".into()),
        ]
    );
}

#[test]
fn a_registered_style_fallback_embeds_the_borrowed_design_after_the_requested_one() {
    let face = face_for("sans-bolditalic");
    let families = embed_runs(&[Run { text: "tζ", face }]).expect("embeds");
    let requested = families
        .iter()
        .find(|family| family.weight == Some(700) && family.style == Some(FontStyle::Italic))
        .expect("the requested design is embedded");
    let bold = families
        .iter()
        .find(|family| family.weight == Some(700) && family.style == Some(FontStyle::Normal))
        .expect("the bold design is embedded");
    let variable = face.css_variable().expect("a registered face");
    let (_, value) = families[0]
        .variables
        .iter()
        .find(|(name, _)| name == variable)
        .expect("the face is bound");
    assert!(
        value.starts_with(&format!("\"{}\", \"{}\"", requested.name, bold.name)),
        "{value}"
    );
}

#[test]
fn an_italic_request_without_an_italic_design_keeps_the_upright_chain() {
    let mut registry = FontRegistry::new();
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/defaults/fonts");
    registry
        .register_file(
            "upright",
            fonts.join("LexicaUltralegible-Bold.ttf"),
            FontWeight::Bold,
            FontStyle::Normal,
        )
        .expect("registers");
    registry
        .register_file(
            "upright",
            fonts.join("LexicaUltralegible-Regular.ttf"),
            FontWeight::Normal,
            FontStyle::Normal,
        )
        .expect("registers");
    let face = registry
        .resolve("upright", FontWeight::Bold, FontStyle::Italic)
        .expect("resolves");
    assert_eq!(
        designs("tΆ", &face),
        [
            ("t".into(), "upright 700 normal".into()),
            ("Ά".into(), "upright 400 normal".into()),
        ]
    );
}
