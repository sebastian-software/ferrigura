//! The faces of code spans: the default mono designs, marked so that a run in one refers to the
//! mono family by a variable, which the embedded fonts bind only when such a run is drawn.

mod support;

use ferrigura_text::{
    CODE_VARIABLE, FontFamily, FontStyle, FontWeight, Run, code_face, embed_runs, measure,
};
use support::{default_face, load_default_fixtures};

#[test]
fn a_code_face_is_the_mono_design_and_measures_as_it() {
    load_default_fixtures();
    for (weight, style) in [
        (FontWeight::Normal, FontStyle::Normal),
        (FontWeight::Normal, FontStyle::Italic),
        (FontWeight::Bold, FontStyle::Normal),
        (FontWeight::Bold, FontStyle::Italic),
    ] {
        let code = code_face(weight, style);
        let mono = default_face(FontFamily::Mono, weight, style);
        assert!(code.is_code());
        assert!(!mono.is_code());
        assert_eq!(code.family(), FontFamily::Mono);
        assert_eq!(code.file_name(), mono.file_name());
        assert_eq!(
            measure(code, "run()", 16.0).unwrap(),
            measure(mono, "run()", 16.0).unwrap()
        );
    }
}

#[test]
fn binds_the_code_variable_only_when_a_code_run_is_drawn() {
    load_default_fixtures();
    let sans = default_face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal);
    let mono = default_face(FontFamily::Mono, FontWeight::Normal, FontStyle::Normal);
    let code = code_face(FontWeight::Normal, FontStyle::Normal);
    let variables = |runs: &[Run<'_, '_>]| -> Vec<(String, String)> {
        embed_runs(runs)
            .unwrap()
            .into_iter()
            .flat_map(|family| family.variables)
            .collect()
    };
    let mono_only = [
        Run {
            text: "call",
            face: sans,
        },
        Run {
            text: "int",
            face: mono,
        },
    ];
    assert!(variables(&mono_only).is_empty());

    let with_code = [
        Run {
            text: "call",
            face: sans,
        },
        Run {
            text: "int",
            face: mono,
        },
        Run {
            text: "run()",
            face: code,
        },
    ];
    let families = embed_runs(&with_code).unwrap();
    // The code run shares the mono family's subset: one mono family, holding both texts.
    let monos: Vec<_> = families
        .iter()
        .filter(|family| family.family == FontFamily::Mono)
        .collect();
    assert_eq!(monos.len(), 1);
    assert_eq!(
        variables(&with_code),
        [(CODE_VARIABLE.to_owned(), monos[0].css_family.clone())]
    );
}
