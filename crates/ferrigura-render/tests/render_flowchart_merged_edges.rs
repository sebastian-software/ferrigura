//! Integration test for the merged edges of `elk.mergeEdges` (`flowchart/merge.rs`): the step
//! runs only when the option is set.

use ferrigura_model::config::{MermaidConfig, defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::flowchart;
use ferrigura_render::style::Tone;
use ferrigura_render::unified::Section;
use serde_json::json;

fn render(text: &str, config: serde_json::Value) -> String {
    let mut value = defaults();
    if let (Some(map), serde_json::Value::Object(extra)) = (value.as_object_mut(), config) {
        for (key, field) in extra {
            map.insert(key, Value::from(field));
        }
    }
    let config: MermaidConfig = typed(&value).expect("valid config");
    let globals = Globals::of(&config);
    let light = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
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
        id: "m",
    };
    flowchart::render(&ctx).expect("renders")
}

#[test]
fn edges_into_one_side_share_one_arrowhead_only_with_the_option() {
    let text = "flowchart TB\n  a --> t\n  b --> t\n  c --> t\n";
    let plain = render(text, json!({}));
    let off = render(text, json!({ "elk": { "mergeEdges": false } }));
    let on = render(text, json!({ "elk": { "mergeEdges": true } }));
    assert_eq!(off, plain);
    assert_eq!(plain.matches("marker-end=").count(), 3);
    assert_eq!(on.matches("marker-end=").count(), 1);
    assert_eq!(on.matches("data-et=\"edge\"").count(), 3);
}
