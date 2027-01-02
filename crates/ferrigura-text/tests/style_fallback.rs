//! All weights of the default family cover the same characters. The explicitly registered
//! Lexica fixtures exercise style fallback for families with differing character coverage.

mod support;

use std::path::Path;

use base64::Engine;
use ferrigura_text::{
    Face, FontFamily, FontRegistry, FontStyle, FontWeight, Run, embed_runs, fallback_runs, measure,
    missing_glyph_positions,
};
use support::{default_face, face_for};

fn sans(weight: FontWeight, style: FontStyle) -> &'static Face {
    default_face(FontFamily::Sans, weight, style)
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
fn every_default_weight_and_slant_keeps_greek_in_the_requested_design() {
    for weight in [300, 400, 500, 525, 575, 600, 700] {
        for style in [FontStyle::Normal, FontStyle::Italic] {
            let face = sans(FontWeight::Number(weight), style);
            let text = "aζθΆΦb";
            let run = Run { text, face };
            assert_eq!(face.weight().css_value(), weight);
            assert_eq!(face.style(), style);
            assert_eq!(missing_glyph_positions(run).unwrap(), []);
            let parts = fallback_runs(run);
            assert_eq!(parts.len(), 1);
            assert!(std::ptr::eq(parts[0].face, face));
            let families = embed_runs(&[run]).unwrap();
            let rules = font_faces(&families[0].css);
            assert_eq!(rules.len(), 1);
            let descriptor = if weight == 400 { "400" } else { "300 700" };
            assert!(rules[0].0.contains(&format!(
                "font-weight:{descriptor};font-style:{};",
                style.css_keyword()
            )));
            assert!(!rules[0].0.contains("font-variation-settings"));
            let mut registry = FontRegistry::new();
            registry
                .register("Subset", rules[0].1.clone(), FontWeight::Normal, style)
                .unwrap();
            let subset = registry
                .resolve("Subset", FontWeight::Number(weight), style)
                .unwrap();
            assert_eq!(subset.weight().css_value(), weight);
            assert_eq!(
                measure(&subset, text, 16.0).unwrap(),
                measure(face, text, 16.0).unwrap()
            );
        }
    }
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
            (declarations.to_owned(), support::unpack_font(data))
        })
        .collect()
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
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lexica");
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
