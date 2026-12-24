//! Public integration tests for configuration layering, sanitization, layout bounds, and typed views.

use std::collections::BTreeMap;

use ferrigura_model::config::{
    Outcome, SiteConfig, assign_with_depth, bound_layout_sizes, deep_merge, defaults, effective,
    sanitize_directive, sanitize_grid_placements, type_warnings, typed_section, typed_top,
    user_theme_variables,
};
use ferrigura_model::value::{Value, drop_iterative};

macro_rules! json {
    ($($tokens:tt)*) => {
        Value::from(serde_json::json!($($tokens)*))
    };
}

#[test]
fn bound_layout_sizes_clamps_numbers_strings_theme_font_sizes_and_sections() {
    let mut cfg = json!({
        "fontSize": 9999,
        "themeVariables": {
            "fontSize": "8000px"
        },
        "flowchart": {
            "fontSize": "-5",
            "nodeSpacing": 100000,
            "rankSpacing": "70000",
            "padding": 15,
            "wrappingWidth": "not-a-number"
        },
        "mindmap": {
            "padding": -20
        }
    });
    bound_layout_sizes(&mut cfg);

    assert_eq!(cfg.get("fontSize"), Some(&Value::Number(4096.0)));
    assert_eq!(
        cfg.get("themeVariables").and_then(|v| v.get("fontSize")),
        Some(&Value::from("4096px"))
    );
    let flowchart = cfg.get("flowchart").expect("flowchart section");
    assert_eq!(flowchart.get("fontSize"), Some(&Value::from("0")));
    assert_eq!(flowchart.get("nodeSpacing"), Some(&Value::Number(65536.0)));
    assert_eq!(flowchart.get("rankSpacing"), Some(&Value::from("65536")));
    assert_eq!(flowchart.get("padding"), Some(&Value::Number(15.0)));
    assert_eq!(
        flowchart.get("wrappingWidth"),
        Some(&Value::from("not-a-number"))
    );
    assert_eq!(
        cfg.get("mindmap").and_then(|v| v.get("padding")),
        Some(&Value::Number(0.0))
    );

    // Also cover themeVariables.fontSize with non-px suffix (leading_integer fallback) and numeric value.
    let mut leading_int = json!({
        "themeVariables": { "fontSize": "9000em" }
    });
    bound_layout_sizes(&mut leading_int);
    assert_eq!(
        leading_int
            .get("themeVariables")
            .and_then(|v| v.get("fontSize")),
        Some(&Value::from("4096px"))
    );

    let mut numeric_theme_font = json!({
        "themeVariables": { "fontSize": 5000 }
    });
    bound_layout_sizes(&mut numeric_theme_font);
    assert_eq!(
        numeric_theme_font
            .get("themeVariables")
            .and_then(|v| v.get("fontSize")),
        Some(&Value::Number(4096.0))
    );
}

#[test]
fn type_warnings_typed_top_and_typed_section_cover_errors_and_missing_defaults() {
    let mut cfg = defaults();
    if let Some(flowchart) = cfg.get_mut("flowchart").and_then(Value::as_object_mut) {
        flowchart.insert("rankSpacing".to_owned(), Value::from("75"));
    }
    let warnings = type_warnings(&cfg);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].path, "flowchart.rankSpacing");
    assert_eq!(warnings[0].outcome, Outcome::Read(75.0));

    // Non-object value fails typed_top cleanly.
    assert!(typed_top(&Value::Null).is_err());

    // Section key not in schema returns deserialized value as-is.
    let custom = json!({ "custom": { "a": 1 } });
    let decoded: BTreeMap<String, i64> =
        typed_section(&custom, "custom").expect("untyped custom section");
    assert_eq!(decoded.get("a"), Some(&1));

    // Schema section without a default (`dompurifyConfig`) with wrong type returns T::default().
    let bad_section = json!({ "dompurifyConfig": 42 });
    let defaulted: BTreeMap<String, Value> =
        typed_section(&bad_section, "dompurifyConfig").expect("defaulted section");
    assert!(defaulted.is_empty());
}

#[test]
fn site_config_accessors_full_layer_and_effective_for_cover_all_variants() {
    let site_settings = json!({
        "theme": "redux-dark-color",
        "themeVariables": { "primaryColor": "#112233" },
        "customSection": { "flag": true }
    });
    let site = SiteConfig::new(Some(&site_settings));
    assert_eq!(site.settings(), &site_settings);
    assert_eq!(site.site_theme(), "redux-dark-color");
    assert!(site.has_theme_overrides());
    assert!(!site.is_default());

    // effective_for includes customSection overrides absent from base defaults and merges directive arrays/objects.
    let directive = json!({
        "theme": "redux-color",
        "themeVariables": { "secondaryColor": "#445566" },
        "customSection": { "extra": [1, 2] },
        "flowchart": { "padding": 24 },
        "secure": ["ignored"],
        "journey": { "actorColours": ["#123456"] }
    });
    let (selected, layer) =
        site.effective_for(Some("customSection"), &["flowchart", "journey"], &directive);
    let resolved = site.resolve_theme_variables(&layer, &selected);
    assert_eq!(
        selected.get("customSection").and_then(|v| v.get("flag")),
        Some(&Value::Bool(true))
    );
    assert!(matches!(
        resolved,
        ferrigura_model::config::ResolvedThemeVariables::Custom(_)
    ));

    // effective_for inserting brand-new object and array keys absent from base defaults.
    let (with_obj, _) = site.effective_for(
        Some("nodeColors"),
        &[],
        &json!({ "nodeColors": { "a": "#ffffff" } }),
    );
    assert!(with_obj.get("nodeColors").is_some());
    let (with_arr, _) = site.effective_for(
        Some("nodeColors"),
        &[],
        &json!({ "nodeColors": ["#ffffff"] }),
    );
    assert!(with_arr.get("nodeColors").is_some());

    // Non-object site config triggers FirstLayer::Full and shared Arc drop branch on clone.
    let full_site = SiteConfig::new(Some(&Value::Array(vec![Value::Number(1.0)])));
    let full_clone = full_site.clone();
    assert_eq!(full_site, full_clone);
    let (full_selected, _) = full_site.effective_for(Some("flowchart"), &[], &json!({}));
    assert!(full_selected.is_object());
    drop(full_clone);
    drop(full_site);

    // user_theme_variables covers both fast return (no themeVariables/fontFamily) and directive merge.
    let direct = user_theme_variables(Some(&site_settings), &json!({ "fontSize": 14 }));
    assert_eq!(direct.get("primaryColor"), Some(&Value::from("#112233")));
    let with_font = user_theme_variables(
        Some(&site_settings),
        &json!({ "fontFamily": "Inter", "themeVariables": { "lineColor": "#abcdef" } }),
    );
    assert_eq!(with_font.get("fontFamily"), Some(&Value::from("Inter")));
    assert_eq!(with_font.get("lineColor"), Some(&Value::from("#abcdef")));

    // Non-object/falsy fontFamily and pre-existing themeVariables.fontFamily in add_font_family_variable.
    for falsy in [
        Value::Null,
        Value::Bool(false),
        Value::Number(0.0),
        Value::from(""),
    ] {
        let out = effective(
            None,
            Some("flowchart"),
            &Value::Object(BTreeMap::from([("fontFamily".to_owned(), falsy)])),
        );
        assert!(out.get("themeVariables").is_some());
    }
    let truthy_arr = effective(
        None,
        Some("flowchart"),
        &json!({ "fontFamily": ["Inter"], "look": 123 }),
    );
    assert!(truthy_arr.get("themeVariables").is_some());
    let own_font = user_theme_variables(
        None,
        &json!({ "fontFamily": "Ignored", "themeVariables": { "fontFamily": "Georgia" } }),
    );
    assert_eq!(own_font.get("fontFamily"), Some(&Value::from("Georgia")));
}

#[test]
fn assign_with_depth_and_deep_merge_cover_depth_zero_arrays_and_recursion_caps() {
    // assign_with_depth at depth 0: overwrite object key, ignore Null into object, replace primitive.
    let mut obj = json!({ "a": 1, "b": 2 });
    assign_with_depth(&mut obj, &json!({ "a": 10 }), 0);
    assert_eq!(obj.get("a"), Some(&Value::Number(10.0)));
    assign_with_depth(&mut obj, &Value::Null, 0);
    assert_eq!(obj.get("b"), Some(&Value::Number(2.0)));

    let mut prim = Value::Number(1.0);
    assign_with_depth(&mut prim, &Value::from("replaced"), 0);
    assert_eq!(prim, Value::from("replaced"));

    // deep_merge on arrays (index-wise merge + append) and mismatched types.
    let mut arr = json!([{"x": 1}, 2]);
    deep_merge(&mut arr, &json!([{"y": 3}, 4, 5]));
    assert_eq!(arr, json!([{"x": 1, "y": 3}, 4, 5]));

    let mut replaced = json!(1);
    deep_merge(&mut replaced, &json!("two"));
    assert_eq!(replaced, json!("two"));

    // Recursion cap (MAX_DEPTH = 128) for both assign_with_depth and deep_merge.
    let mut deep_a = Value::Number(1.0);
    let mut deep_b = Value::Number(2.0);
    for _ in 0..135 {
        deep_a = Value::Object(BTreeMap::from([("k".to_owned(), deep_a)]));
        deep_b = Value::Object(BTreeMap::from([("k".to_owned(), deep_b)]));
    }
    assign_with_depth(&mut deep_a, &deep_b, 200);
    deep_merge(&mut deep_a, &deep_b);
    drop_iterative(deep_a);
    drop_iterative(deep_b);
}

#[test]
fn sanitize_grid_placements_and_sanitize_directive_cover_dictionaries_css_and_depth() {
    // sanitize_grid_placements on array and primitive inputs.
    let mut arr = json!([{"row": 1}]);
    assert!(sanitize_grid_placements(&mut arr).is_ok());
    assert_eq!(arr, Value::Array(Vec::new()));
    let mut prim = Value::Bool(true);
    assert!(sanitize_grid_placements(&mut prim).is_ok());

    // Invalid row/column on both single and repeated array placements.
    let mut bad_single = json!({ "n1": { "row": 1.5, "column": 0 } });
    let err_single = sanitize_grid_placements(&mut bad_single).unwrap_err();
    assert!(err_single.contains("grid placement \"n1\""), "{err_single}");

    let mut bad_repeated = json!({ "n2": [{ "row": 0 }, { "column": "nope" }] });
    let err_repeated = sanitize_grid_placements(&mut bad_repeated).unwrap_err();
    assert!(
        err_repeated.contains("grid placement \"n2[1]\""),
        "{err_repeated}"
    );

    // sanitize_directive on array, primitive, dictionaries (nodeColors, filenameIcons, extensionIcons),
    // CSS/fontFamily rules, themeVariables proto/constr, and sanitizer markup/dunder/secure stripping.
    let mut arr_dir = json!([
        {
            "themeCSS": "} { unbalanced",
            "fontFamily": "Inter; color: red",
            "nodeColors": {
                "okHex": "#abc",
                "okRgb": "rgb(1, 2, 3)",
                "okName": "rebeccapurple",
                "badVal": "url(evil)",
                "__hidden": "#fff",
                "prototype": "#fff",
                "constructor": "#fff"
            },
            "filenameIcons": {
                "Cargo.toml": "mdi:rust",
                "bad": "not valid!",
                "__proto__": "ok"
            },
            "extensionIcons": {
                "rs": "rust_icon",
                "bad": 123
            },
            "themeVariables": {
                "primaryColor": "#112233",
                "prototype": "#000",
                "constructor": "#000"
            }
        },
        42
    ]);
    sanitize_directive(&mut arr_dir);
    let first = &arr_dir.as_array().expect("array")[0];
    assert_eq!(
        first.get("themeCSS"),
        Some(&Value::from("{ /* ERROR: Unbalanced CSS */ }"))
    );
    assert_eq!(first.get("fontFamily"), Some(&Value::from("")));
    let node_colors = first
        .get("nodeColors")
        .and_then(Value::as_object)
        .expect("nodeColors");
    assert_eq!(node_colors.len(), 3);
    assert!(node_colors.contains_key("okHex"));
    let fn_icons = first
        .get("filenameIcons")
        .and_then(Value::as_object)
        .expect("filenameIcons");
    assert_eq!(fn_icons.len(), 1);
    assert!(fn_icons.contains_key("Cargo.toml"));
    let ext_icons = first
        .get("extensionIcons")
        .and_then(Value::as_object)
        .expect("extensionIcons");
    assert_eq!(ext_icons.len(), 1);
    assert!(ext_icons.contains_key("rs"));
    let tv = first
        .get("themeVariables")
        .and_then(Value::as_object)
        .expect("themeVariables");
    assert!(!tv.contains_key("prototype"));
    assert!(!tv.contains_key("constructor"));

    // Directive with markup, secure key, dunder key, and array-wrapped themeVariables proto/secure/dunder keys.
    let mut tv_arr_dir = json!({
        "themeVariables": [{ "prototype": "#000", "constructor": "#111", "primaryColor": "#223344" }]
    });
    sanitize_directive(&mut tv_arr_dir);
    let tv_entry = &tv_arr_dir
        .get("themeVariables")
        .and_then(Value::as_array)
        .expect("tv array")[0];
    assert_eq!(tv_entry.get("prototype"), None);
    assert_eq!(tv_entry.get("constructor"), None);

    let out = effective(
        None,
        Some("flowchart"),
        &json!({
            "secure": ["theme"],
            "themeVariables": [{ "secure": ["theme"], "__dunder": "drop", "primaryColor": "#112233" }],
            "flowchart": {
                "curve": "<script>alert(1)</script>",
                "__secret": "drop",
                "padding": 12
            }
        }),
    );
    let fc = out.get("flowchart").expect("flowchart");
    assert_ne!(
        fc.get("curve"),
        Some(&Value::from("<script>alert(1)</script>"))
    );
    assert_eq!(fc.get("__secret"), None);

    // Depth-cap paths in sanitize_directive_inner, sanitize_theme_variables, and sanitize_inner (MAX_DEPTH = 128).
    let mut deep_arr = Value::String("x".to_owned());
    let mut deep_obj = Value::String("x".to_owned());
    let mut deep_prim = Value::Bool(true);
    for _ in 0..135 {
        deep_arr = Value::Array(vec![deep_arr]);
        deep_obj = Value::Object(BTreeMap::from([("flowchart".to_owned(), deep_obj)]));
        deep_prim = Value::Array(vec![deep_prim]);
    }
    sanitize_directive(&mut deep_arr);
    sanitize_directive(&mut deep_obj);
    sanitize_directive(&mut deep_prim);
    drop_iterative(deep_arr);
    drop_iterative(deep_obj);
    drop_iterative(deep_prim);

    let mut deep_tv_obj = Value::Object(BTreeMap::from([("a".to_owned(), Value::from("x"))]));
    let mut deep_tv_str = Value::from("ok");
    let mut deep_tv_num = Value::Number(1.0);
    for _ in 0..130 {
        deep_tv_obj = Value::Array(vec![deep_tv_obj]);
        deep_tv_str = Value::Array(vec![deep_tv_str]);
        deep_tv_num = Value::Array(vec![deep_tv_num]);
    }
    let mut dir_tv = Value::Object(BTreeMap::from([("themeVariables".to_owned(), deep_tv_obj)]));
    sanitize_directive(&mut dir_tv);
    let mut dir_tv_str =
        Value::Object(BTreeMap::from([("themeVariables".to_owned(), deep_tv_str)]));
    sanitize_directive(&mut dir_tv_str);
    let mut dir_tv_num =
        Value::Object(BTreeMap::from([("themeVariables".to_owned(), deep_tv_num)]));
    sanitize_directive(&mut dir_tv_num);
    drop_iterative(dir_tv);
    drop_iterative(dir_tv_str);
    drop_iterative(dir_tv_num);

    // Trigger sanitize_inner depth cap via effective() with a 132-deep array inside a known section.
    let mut deep_san = Value::from("ok");
    for _ in 0..132 {
        deep_san = Value::Array(vec![deep_san]);
    }
    let _ = effective(
        None,
        Some("flowchart"),
        &Value::Object(BTreeMap::from([("flowchart".to_owned(), deep_san)])),
    );
}

#[test]
fn diagram_text_loses_removed_and_integrator_only_keys_and_keeps_only_whole_pins() {
    // Mermaid 13 keeps `look`, `htmlLabels`, `themeCSS`, `sectionFills` and the integrator-only
    // keys out of diagram text, at the top level and in the sections.
    let mut directive = json!({
        "look": "handDrawn",
        "htmlLabels": false,
        "securityLevel": "loose",
        "imageLabels": true,
        "theme": "forest",
        "flowchart": { "htmlLabels": false, "look": "classic", "curve": "basis" },
        "journey": { "sectionFills": ["#fff"], "look": "neo" },
        "state": { "look": "classic", "groupTitlePosition": "top-right" },
        "themeVariables": { "primaryColor": "#fff" },
        "tala": { "pins": { "A": { "x": 10, "y": -20, "w": 3 }, "B": { "x": 0.5, "y": 0 } } }
    });
    sanitize_directive(&mut directive);
    assert_eq!(directive["look"], Value::Null);
    assert_eq!(directive["htmlLabels"], Value::Null);
    assert_eq!(directive["securityLevel"], Value::Null);
    assert_eq!(directive["imageLabels"], Value::Null);
    assert_eq!(directive["theme"], json!("forest"));
    assert_eq!(
        directive["themeVariables"],
        json!({ "primaryColor": "#fff" })
    );
    assert_eq!(directive["flowchart"], json!({ "curve": "basis" }));
    assert_eq!(directive["journey"], json!({}));
    assert_eq!(
        directive["state"],
        json!({ "groupTitlePosition": "top-right" })
    );
    assert_eq!(
        directive["tala"],
        json!({ "pins": { "A": { "x": 10, "y": -20 } } })
    );

    // Pins that are not a map of node ids pin nothing.
    let mut directive = json!({ "tala": { "pins": "A: 10, 20" } });
    sanitize_directive(&mut directive);
    assert_eq!(directive["tala"]["pins"], Value::Null);

    // Only the site sets the look now, and a look that is not a name falls back to the type's.
    let site = json!({ "look": 5 });
    let config = effective(
        Some(&site),
        Some("flowchart"),
        &json!({ "look": "classic" }),
    );
    assert_eq!(config["look"], json!("neo"));

    // A directive that is not an object stays as it is.
    let mut directive = json!("look: classic");
    sanitize_directive(&mut directive);
    assert_eq!(directive, json!("look: classic"));
}
