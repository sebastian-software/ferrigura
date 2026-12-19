//! Stylesheet tests for the flowchart renderer: verifies theme variables, design tokens, dark and
//! adaptive `light-dark()` declarations, look-dependent rules, and `classDef` emission.

use ferrigura_model::config::{MermaidConfig, defaults, typed};
use ferrigura_model::flowchart::FlowClass;
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::context::{Globals, ThemeView};
use ferrigura_render::design::Tone;
use ferrigura_render::flowchart::style::{design_defs, look_defs, style_sheet};

fn config(theme: &str, look: &str) -> MermaidConfig {
    let mut value = defaults();
    if let Some(object) = value.as_object_mut() {
        object.insert("theme".to_owned(), Value::from(theme));
        object.insert("look".to_owned(), Value::from(look));
    }
    typed(&value).expect("the defaults read back into the configuration types")
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

#[test]
fn style_sheet_covers_themes_looks_and_class_defs() {
    let classes = vec![
        FlowClass {
            id: "accent".to_owned(),
            styles: vec![
                "fill:#e0f2fe".to_owned(),
                "stroke:#0284c7".to_owned(),
                "color:#0c4a6e".to_owned(),
            ],
        },
        FlowClass {
            id: "unsafe{bad}".to_owned(),
            styles: vec!["fill:#ff0000".to_owned()],
        },
    ];
    for theme in ["redux-color", "redux-dark-color", "default"] {
        for look in ["classic", "neo"] {
            let variables = Theme::from_name(theme).variables(None);
            let tokens = ThemeTokens::from_value(&variables);
            let sheet = unescape(&style_sheet(
                "flowchart",
                ThemeView {
                    light: &tokens,
                    dark: None,
                },
                &Globals::of(&config(theme, look)),
                &classes,
            ));
            assert!(sheet.contains("#flowchart{"), "{theme}/{look}");
            assert!(sheet.contains("--groupHue"), "{theme}/{look}");
            assert!(sheet.contains("#flowchart .accent"), "{theme}/{look}");
            assert!(sheet.contains("fill:#e0f2fe"), "{theme}/{look}");
            assert!(sheet.contains("color:#0c4a6e"), "{theme}/{look}");
            assert!(!sheet.contains("unsafe{bad}"), "{theme}/{look}");
            assert!(sheet.contains("white-space"), "{theme}/{look}: {sheet}");
        }
    }
}

#[test]
fn adaptive_style_sheet_merges_light_and_dark_schemes() {
    let light_vars = Theme::ReduxColor.variables(None);
    let dark_vars = Theme::ReduxDarkColor.variables(None);
    let light = ThemeTokens::from_value(&light_vars);
    let dark = ThemeTokens::from_value(&dark_vars);
    let sheet = unescape(&style_sheet(
        "flowchart",
        ThemeView {
            light: &light,
            dark: Some(&dark),
        },
        &Globals::of(&config("redux-color", "neo")),
        &[],
    ));
    assert!(sheet.contains("light-dark("), "{sheet}");
}

#[test]
fn defs_emit_drop_shadow_filters_for_design_and_look() {
    for tone in [Tone::Light, Tone::Dark] {
        let defs = design_defs("fc", tone);
        assert!(defs.contains("id=\"fc-drop-shadow\""), "{defs}");
        assert!(defs.contains("id=\"fc-drop-shadow-small\""), "{defs}");
    }
    let variables = Theme::ReduxColor.variables(None);
    let tokens = ThemeTokens::from_value(&variables);
    let cfg = config("redux-color", "neo");
    let look = look_defs(
        "fc",
        ThemeView {
            light: &tokens,
            dark: None,
        },
        &Globals::of(&cfg),
    );
    assert!(look.contains("id=\"fc-drop-shadow\""), "{look}");
    assert!(!look.contains("linearGradient"), "{look}");
    let grad_vars = Theme::ReduxColor.variables(Some(&Value::from(
        serde_json::json!({ "useGradient": true }),
    )));
    let grad_tokens = ThemeTokens::from_value(&grad_vars);
    let with_grad = look_defs(
        "fc",
        ThemeView {
            light: &grad_tokens,
            dark: None,
        },
        &Globals::of(&cfg),
    );
    assert!(with_grad.contains("id=\"fc-gradient\""), "{with_grad}");
}
