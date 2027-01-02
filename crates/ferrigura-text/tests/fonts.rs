//! The default font registry: every choice maps to its own face, and the data is a TrueType file.

mod support;

use ferrigura_text::{Face, FontFamily, FontStyle, FontWeight, fonts::FACES};
use support::{default_face, load_default_fixtures};

const FAMILIES: [FontFamily; 2] = [FontFamily::Sans, FontFamily::Mono];
const WEIGHTS: [FontWeight; 2] = [FontWeight::Normal, FontWeight::Bold];
const STYLES: [FontStyle; 2] = [FontStyle::Normal, FontStyle::Italic];

#[test]
fn every_choice_names_its_own_face() {
    for family in FAMILIES {
        for weight in WEIGHTS {
            for style in STYLES {
                let found: &Face = default_face(family, weight, style);
                assert_eq!(found.family(), family);
                assert_eq!(found.weight(), weight);
                assert_eq!(found.style(), style);
            }
        }
    }
}

#[test]
fn sans_digits_are_proportional_by_default_and_align_in_columns() {
    use ferrigura_text::{measure, measure::tabular_width};
    load_default_fixtures();
    for face in FACES
        .iter()
        .filter(|face| face.family() == FontFamily::Sans)
    {
        let width = |s| measure(face, s, 16.0).unwrap();
        assert!(width("111") < width("888"), "{}", face.file_name());
        let column = |s| tabular_width(face, s, 16.0).unwrap();
        for digit in ["1", "2", "3", "4", "5", "6", "7", "8", "9"] {
            assert_eq!(column(digit), column("0"), "{}", face.file_name());
        }
    }
}

#[test]
fn sans_weight_selection_uses_the_continuous_range_in_both_styles() {
    for style in STYLES {
        for (requested, selected) in [
            (1, 300),
            (399, 399),
            (400, 400),
            (401, 401),
            (500, 500),
            (501, 501),
            (575, 575),
            (576, 576),
            (600, 600),
            (601, 601),
            (1000, 700),
        ] {
            let face = default_face(FontFamily::Sans, FontWeight::Number(requested), style);
            assert_eq!(face.weight().css_value(), selected);
            assert_eq!(face.style(), style);
        }
    }
}

#[test]
fn the_registry_holds_nine_distinct_faces() {
    let mut names: Vec<&str> = FACES.iter().map(|f| f.file_name()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 9);
}

#[test]
fn file_names_match_the_default_fonts() {
    assert_eq!(
        default_face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal).file_name(),
        "FerriguraSans-Variable.ttf"
    );
    assert_eq!(
        default_face(FontFamily::Sans, FontWeight::Normal, FontStyle::Italic).file_name(),
        "FerriguraSans-VariableItalic.ttf"
    );
    assert_eq!(
        default_face(FontFamily::Sans, FontWeight::Bold, FontStyle::Normal).file_name(),
        "FerriguraSans-Variable.ttf"
    );
    assert_eq!(
        default_face(FontFamily::Sans, FontWeight::Bold, FontStyle::Italic).file_name(),
        "FerriguraSans-VariableItalic.ttf"
    );
    assert_eq!(
        default_face(FontFamily::Mono, FontWeight::Normal, FontStyle::Normal).file_name(),
        "AtkinsonHyperlegibleMono-Regular.ttf"
    );
}

#[test]
fn every_face_is_a_truetype_file() {
    load_default_fixtures();
    for found in FACES {
        let data = found.data();
        assert!(data.len() > 1000, "{} is too small", found.file_name());
        // sfnt version 1.0, as used by TrueType outlines.
        assert_eq!(&data[..4], &[0, 1, 0, 0], "{}", found.file_name());
    }
}

#[test]
fn css_names_follow_the_choice() {
    assert_eq!(FontFamily::Sans.css_suffix(), "sans");
    assert_eq!(FontFamily::Mono.css_suffix(), "mono");
    assert_eq!(FontFamily::Arrows.css_suffix(), "symbols");
    assert_eq!(FontFamily::TextSymbols.css_suffix(), "text-symbols");
    assert_eq!(FontFamily::Emoji.css_suffix(), "emoji");
    assert_eq!(FontWeight::Normal.css_value(), 400);
    assert_eq!(FontWeight::Bold.css_value(), 700);
    assert_eq!(FontStyle::Normal.css_keyword(), "normal");
    assert_eq!(FontStyle::Italic.css_keyword(), "italic");
}

#[test]
fn the_fixtures_include_the_license_texts() {
    assert!(
        include_str!("fixtures/defaults/fonts/OFL-Lexica.txt").contains("SIL OPEN FONT LICENSE")
    );
    assert!(
        include_str!("fixtures/defaults/fonts/OFL-AtkinsonMono.txt")
            .contains("SIL OPEN FONT LICENSE")
    );
    assert!(
        include_str!("fixtures/defaults/fonts/OFL-NotoSansMath.txt")
            .contains("SIL OPEN FONT LICENSE")
    );
    assert!(
        include_str!("fixtures/defaults/fonts/OFL-NotoSansSymbols2.txt")
            .contains("SIL OPEN FONT LICENSE")
    );
    assert!(
        include_str!("fixtures/defaults/fonts/LICENSE-TwemojiMozilla.md").contains("CC BY 4.0")
    );
    assert!(include_str!("fixtures/defaults/NOTICE.md").contains("Twemoji"));
}
