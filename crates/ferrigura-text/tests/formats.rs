//! The formats of a run beside its face: sub- and superscripts are measured at their own size and
//! moved off the baseline by the face's `OS/2` metrics, and underline and strike-through leave the
//! measure alone. A formatted run falls back to the other designs of its family as any run does.

mod support;

use ferrigura_text::{
    Face, FontFamily, FontStyle, FontWeight, Run, Script, ScriptMetrics, TextFormat, Word,
    fallback_runs, layout_width, measure, measure_words, script_metrics, split_word_to_fit_width,
};
use support::default_face;

fn sans(weight: FontWeight, style: FontStyle) -> &'static Face {
    default_face(FontFamily::Sans, weight, style)
}

fn regular() -> &'static Face {
    sans(FontWeight::Normal, FontStyle::Normal)
}

fn format(script: Script, underline: bool, strike: bool) -> TextFormat {
    TextFormat {
        script,
        underline,
        strike,
    }
}

#[test]
fn reads_the_script_metrics_of_the_default_faces() {
    // Ferrigura Sans's OS/2: ySubscriptYSize 699, ySubscriptYOffset 140,
    // ySuperscriptYSize 699, ySuperscriptYOffset 479, at 1000 units per em.
    assert_eq!(
        script_metrics(regular()).unwrap(),
        ScriptMetrics {
            sub_scale: 0.699,
            sub_drop: 0.14,
            super_scale: 0.699,
            super_rise: 0.479,
        }
    );
    // Atkinson Hyperlegible Mono: 600, 75, 600, 350.
    let mono = default_face(FontFamily::Mono, FontWeight::Normal, FontStyle::Normal);
    assert_eq!(
        script_metrics(mono).unwrap(),
        ScriptMetrics {
            sub_scale: 0.6,
            sub_drop: 0.075,
            super_scale: 0.6,
            super_rise: 0.35,
        }
    );
}

#[test]
fn sizes_and_moves_a_run_by_its_script() {
    let face = regular();
    let plain = TextFormat::PLAIN;
    assert_eq!(plain.size(face, 16.0).unwrap(), 16.0);
    assert_eq!(plain.rise(face, 16.0).unwrap(), 0.0);
    let sub = format(Script::Sub, false, false);
    assert_eq!(sub.size(face, 16.0).unwrap(), 11.184);
    assert_eq!(sub.rise(face, 16.0).unwrap(), -2.24);
    let sup = format(Script::Super, false, false);
    assert_eq!(sup.size(face, 16.0).unwrap(), 11.184);
    assert_eq!(sup.rise(face, 16.0).unwrap(), 7.664);
    // The lines change neither size nor baseline.
    let lined = format(Script::Baseline, true, true);
    assert_eq!(lined.size(face, 16.0).unwrap(), 16.0);
    assert_eq!(lined.rise(face, 16.0).unwrap(), 0.0);
}

/// Measurement equals drawing: a word is measured at the size the SVG draws it at.
#[test]
fn measures_a_word_at_the_size_it_is_drawn() {
    let face = regular();
    for word_format in [
        TextFormat::PLAIN,
        format(Script::Sub, false, false),
        format(Script::Super, true, false),
        format(Script::Baseline, true, true),
    ] {
        let words = [
            Word::new("H", face),
            Word {
                text: "2O".to_owned(),
                face,
                format: word_format,
            },
        ];
        let drawn = layout_width(measure(face, "H", 16.0).unwrap())
            + layout_width(measure(face, " 2O", word_format.size(face, 16.0).unwrap()).unwrap());
        assert_eq!(
            measure_words(&words, 16.0, str::to_owned).unwrap(),
            drawn,
            "{word_format:?}"
        );
    }
    let sub = format(Script::Sub, false, false);
    assert!(
        layout_width(measure(face, "2", sub.size(face, 16.0).unwrap()).unwrap())
            < layout_width(measure(face, "2", 16.0).unwrap())
    );
}

#[test]
fn a_split_word_keeps_its_format() {
    let face = regular();
    let word = Word {
        text: "abcdef".to_owned(),
        face,
        format: format(Script::Super, true, false),
    };
    let (first, rest) =
        split_word_to_fit_width(&word, &mut |line: &[Word]| Ok(line[0].text.len() <= 3)).unwrap();
    assert_eq!((first.text.as_str(), rest.text.as_str()), ("abc", "def"));
    assert_eq!(first.format, word.format);
    assert_eq!(rest.format, word.format);
}

/// Lexica Ultralegible Bold Italic lacks `ζ`: a formatted bold italic run still takes it from the
/// bold, and its width at the script's size is the sum of its stretches at that size.
#[test]
fn a_formatted_run_borrows_from_another_design_of_its_family() {
    let bold_italic = support::face_for("sans-bolditalic");
    assert!(!bold_italic.covers('ζ'));
    let stretches: Vec<_> = fallback_runs(Run {
        text: "aζb",
        face: bold_italic,
    })
    .into_iter()
    .map(|stretch| {
        (
            stretch.text,
            stretch.face.weight().css_value(),
            stretch.face.style(),
        )
    })
    .collect();
    assert_eq!(
        stretches,
        [
            ("a", 700, FontStyle::Italic),
            ("ζ", 700, FontStyle::Normal),
            ("b", 700, FontStyle::Italic),
        ]
    );
    let sub = format(Script::Sub, true, true);
    let size = sub.size(bold_italic, 16.0).unwrap();
    let word = Word {
        text: "aζb".to_owned(),
        face: bold_italic,
        format: sub,
    };
    let parts: f64 = fallback_runs(Run {
        text: "aζb",
        face: bold_italic,
    })
    .iter()
    .map(|stretch| measure(stretch.face, stretch.text, size).unwrap())
    .sum();
    let measured = measure_words(std::slice::from_ref(&word), 16.0, str::to_owned).unwrap();
    assert_eq!(measured, layout_width(parts));
}
