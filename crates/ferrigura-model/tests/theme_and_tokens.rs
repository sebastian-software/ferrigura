//! Public integration tests for themes, color overrides, error handling, and theme tokens.

use ferrigura_model::theme::tokens::{Family, ThemeTokens};
use ferrigura_model::theme::{Theme, ThemeError};
use ferrigura_model::value::Value;

macro_rules! json {
    ($($tokens:tt)*) => {
        Value::from(serde_json::json!($($tokens)*))
    };
}

#[test]
fn theme_lookup_default_tokens_shared_tokens_and_errors() {
    assert_eq!(Theme::from_name("redux-color"), Theme::ReduxColor);
    assert_eq!(Theme::from_name("redux-dark-color"), Theme::ReduxDarkColor);

    let light_tokens = Theme::ReduxColor.default_tokens();
    let dark_tokens = Theme::ReduxDarkColor.default_tokens();
    assert_ne!(
        light_tokens.background.value(),
        dark_tokens.background.value()
    );

    // tokens_shared reuses default_tokens when overrides are absent/empty and computes when set.
    let shared_default = Theme::ReduxColor.tokens_shared(None);
    assert_eq!(shared_default, light_tokens);
    let shared_custom =
        Theme::ReduxColor.tokens_shared(Some(&json!({ "primaryColor": "#112233" })));
    assert_eq!(
        shared_custom.primary_color.value(),
        Some(&Value::from("#112233"))
    );

    // Array overrides exercise has_overrides(Some(Value::Array(_))) and array-indexed overrides.
    let from_array = Theme::ReduxColor.tokens_shared(Some(&json!(["#abcdef"])));
    assert_eq!(
        from_array.background.value(),
        light_tokens.background.value()
    );

    // Invalid color override surfaces ThemeError message and Display.
    let err: ThemeError = Theme::ReduxColor
        .try_variables(Some(&json!({ "primaryColor": "not-a-color" })))
        .unwrap_err();
    assert!(!err.message().is_empty());
    assert_eq!(err.to_string(), err.message());

    // Non-string color override triggers the "a colour must be a string" error.
    let non_string_err = Theme::ReduxColor
        .try_variables(Some(&json!({ "primaryColor": 123 })))
        .unwrap_err();
    assert!(
        non_string_err.message().contains("colour"),
        "{non_string_err}"
    );
}

#[test]
fn redux_color_overrides_exercise_dark_mode_and_empty_color_fallbacks() {
    // Setting darkMode: true, dark background, dark quadrant1Fill, and clearing defaults triggers
    // all dark-mode branches and fallback computations in redux_color::update_colors.
    let overrides = json!({
        "darkMode": true,
        "background": "#000000",
        "primaryTextColor": "",
        "tertiaryColor": "",
        "primaryBorderColor": "",
        "noteBorderColor": "",
        "quadrant1Fill": "#111111",
        "cScalePeer0": "",
        "cScale0": "#224466",
        "xyChart": { "titleColor": "#123456" }
    });
    let vars = Theme::ReduxColor
        .try_variables(Some(&overrides))
        .expect("redux-color darkMode overrides");
    assert!(vars.get("rectBkgColor").is_some());
    assert!(vars.get("edgeLabelBackground").is_some());
    assert!(vars.get("branchLabelColor").is_some());
    assert!(vars.get("git0").is_some());
}

#[test]
fn redux_dark_color_overrides_exercise_light_and_dark_fallbacks() {
    // Dark mode with cleared derived colors + light quadrant1Fill + custom secondBkg.
    let dark_overrides = json!({
        "darkMode": true,
        "primaryTextColor": "",
        "secondaryColor": "",
        "tertiaryColor": "",
        "primaryBorderColor": "",
        "secondaryBorderColor": "",
        "tertiaryBorderColor": "",
        "noteBorderColor": "",
        "secondaryTextColor": "",
        "tertiaryTextColor": "",
        "arrowheadColor": "",
        "secondBkg": "#222222",
        "quadrant1Fill": "#ffffff",
        "cScalePeer0": "",
        "cScale0": "#335577"
    });
    let dark_vars = Theme::ReduxDarkColor
        .try_variables(Some(&dark_overrides))
        .expect("redux-dark-color darkMode=true overrides");
    assert!(dark_vars.get("edgeLabelBackground").is_some());
    assert!(dark_vars.get("branchLabelColor").is_some());
    assert!(dark_vars.get("git0").is_some());

    // Dark theme with darkMode: false and cleared primaryTextColor hits the "#FFFFFF" arm.
    let light_mode_overrides = json!({
        "darkMode": false,
        "primaryTextColor": ""
    });
    let light_vars = Theme::ReduxDarkColor
        .try_variables(Some(&light_mode_overrides))
        .expect("redux-dark-color darkMode=false overrides");
    assert!(light_vars.get("primaryTextColor").is_some());
}

#[test]
fn theme_tokens_and_family_cover_empty_non_object_and_number_truthiness() {
    let empty = ThemeTokens::empty_shared();
    assert_eq!(empty.background.value(), None);

    let from_null = ThemeTokens::from_value(&Value::Null);
    assert_eq!(from_null, *empty);

    // Token truthiness on numbers (0, NaN, non-zero) and value() accessor.
    let map = json!({
        "primaryColor": "#112233",
        "cScale0": 0,
        "cScale1": 5,
        "cScale99": "#999999",
        "unknownVar": "ignored"
    });
    let tokens = ThemeTokens::from_value(&map);
    assert_eq!(tokens.primary_color.value(), Some(&Value::from("#112233")));
    assert!(!tokens.c_scale.get(0).truthy());
    assert!(tokens.c_scale.get(1).truthy());
    assert_eq!(
        tokens.c_scale.get(99).value(),
        Some(&Value::from("#999999"))
    );

    // Family::default() and Family::new() directly.
    let default_family: Family<4> = Family::default();
    assert_eq!(default_family.get(0).value(), None);
    let built = Family::<4>::new(&map, "cScale", 0);
    assert_eq!(built.get(1).value(), Some(&Value::Number(5.0)));
    assert_eq!(built.get(99).value(), Some(&Value::from("#999999")));
    let from_non_obj = Family::<4>::new(&Value::Null, "cScale", 0);
    assert_eq!(from_non_obj.get(0).value(), None);
}
