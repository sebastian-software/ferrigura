//! Integration tests for the flowchart ellipse `(-text-)` of Mermaid 13: its role on the ELK
//! path, and how it stretches with a node the pilot resizes.

use ferrigura_model::config::{MermaidConfig, defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::flowchart;
use ferrigura_render::flowchart::pilot;
use ferrigura_render::style::Tone;
use ferrigura_render::unified::Section;
use serde_json::json;

fn setup(config: serde_json::Value) -> (MermaidConfig, Globals, ThemeTokens) {
    let mut value = defaults();
    if let (Some(map), serde_json::Value::Object(extra)) = (value.as_object_mut(), config) {
        for (key, field) in extra {
            map.insert(key, Value::from(field));
        }
    }
    let config = typed(&value).expect("valid config");
    let globals = Globals::of(&config);
    let light = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
    (config, globals, light)
}

fn number_after<'a>(text: &'a str, key: &str) -> (f64, &'a str) {
    let start = text.find(key).unwrap_or_else(|| panic!("no {key}")) + key.len();
    let rest = &text[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .unwrap_or(rest.len());
    (rest[..end].parse().expect("a number"), &rest[end..])
}

#[test]
fn an_ellipse_stretches_with_the_node_the_pilot_resizes() {
    let text = "flowchart LR\n  A(-Start-) --> B[Next]\n";
    let (config, globals, light) = setup(json!({}));
    let mut section = Section::of(&config);
    section.tone = Tone::Light;
    let diagram = ferrigura_syntax::flowchart::parse(text).expect("parses");
    let ctx = Context {
        fonts: None,
        diagram: &diagram,
        section: &section,
        globals: &globals,
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        id: "e",
    };
    let svg = flowchart::render(&ctx).expect("renders");
    assert!(svg.contains("data-role=\"terminal\""), "{svg}");

    let mut geometry = pilot::elk_geometry(&ctx).expect("geometry");
    let mut grown = None;
    for node in geometry["nodes"].as_array_mut().expect("nodes") {
        if node["id"].as_str() == Some("A") {
            let width = node["width"].as_f64().expect("a width") * 2.0;
            node["width"] = json!(width);
            grown = Some((node["x"].as_f64().expect("x"), width));
        }
    }
    let (x, width) = grown.expect("node A");
    let painted = pilot::paint_captured(&ctx, geometry).expect("paints");
    // The edge leaves the stretched ellipse at its right end.
    let edge = &painted[painted
        .find("L_A_B_0")
        .map(|end| painted[..end].rfind("d=\"M").expect("a path") + 4)
        .expect("the edge")..];
    let (start, _) = number_after(edge, "");
    let right = x + width / 2.0;
    assert!((start - right).abs() < 1.0, "{start} against {right}");
}
