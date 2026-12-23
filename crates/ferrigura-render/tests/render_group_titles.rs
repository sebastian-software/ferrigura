//! Integration tests for the group title positions of Mermaid 13 (`groupTitlePosition`,
//! `titlePosition`) in flowchart, class and state diagrams.

use ferrigura_model::config::{MermaidConfig, defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::style::{Roles, Tone};
use ferrigura_render::unified::Section;
use ferrigura_render::{class, flowchart, state};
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

/// Renders a text of one of the unified types with `config` laid over the defaults.
fn render(text: &str, config: serde_json::Value, roles: Roles) -> String {
    let (config, globals, light) = setup(config);
    let mut section = Section::of(&config);
    section.tone = Tone::Light;
    section.roles = roles;
    let theme = ThemeView {
        light: &light,
        dark: None,
    };
    match roles {
        Roles::Class => {
            let diagram = ferrigura_syntax::class::parse(text).expect("parses");
            class::render(&Context {
                fonts: None,
                diagram: &diagram,
                section: &section,
                globals: &globals,
                theme,
                id: "g",
            })
        }
        Roles::State => {
            let diagram = ferrigura_syntax::state::parse(text).expect("parses");
            state::render(&Context {
                fonts: None,
                diagram: &diagram,
                section: &section,
                globals: &globals,
                theme,
                id: "g",
            })
        }
        _ => {
            let diagram = ferrigura_syntax::flowchart::parse(text).expect("parses");
            flowchart::render(&Context {
                fonts: None,
                diagram: &diagram,
                section: &section,
                globals: &globals,
                theme,
                id: "g",
            })
        }
    }
    .expect("renders")
}

fn number_after<'a>(text: &'a str, key: &str) -> (f64, &'a str) {
    let start = text.find(key).unwrap_or_else(|| panic!("no {key}")) + key.len();
    let rest = &text[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .unwrap_or(rest.len());
    (rest[..end].parse().expect("a number"), &rest[end..])
}

/// The frame of the first group (`x`, `y`, width, height) and the translation of its title.
fn group_title(svg: &str, group: &str) -> ([f64; 4], (f64, f64)) {
    let start = svg
        .find(&format!("-{group}\" data-look"))
        .unwrap_or_else(|| panic!("no group {group}"));
    let rest = &svg[start..];
    let (x, rest) = number_after(rest, " x=\"");
    let (y, rest) = number_after(rest, " y=\"");
    let (width, rest) = number_after(rest, " width=\"");
    let (height, rest) = number_after(rest, " height=\"");
    let label = &rest[rest.find("cluster-label").expect("a title")..];
    let (tx, label) = number_after(label, "translate(");
    let (ty, _) = number_after(label, ", ");
    ([x, y, width, height], (tx, ty))
}

const FLOWCHART: &str =
    "flowchart LR\n  subgraph G [Group title]\n    A[One] --> B[Two]\n  end\n  B --> C[Out]\n";

#[test]
fn each_group_title_position_puts_the_title_on_its_border_and_side() {
    for (position, bottom, side) in [
        ("top-left", false, -1),
        ("top-center", false, 0),
        ("top-right", false, 1),
        ("bottom-left", true, -1),
        ("bottom-center", true, 0),
        ("bottom-right", true, 1),
    ] {
        let svg = render(
            FLOWCHART,
            json!({ "groupTitlePosition": position }),
            Roles::Flowchart,
        );
        let ([x, y, width, height], (tx, ty)) = group_title(&svg, "G");
        let middle = y + height / 2.0;
        assert_eq!(ty > middle, bottom, "{position}: {ty} against {middle}");
        let center = x + width / 2.0;
        match side {
            -1 => assert!(tx < x + width / 4.0, "{position}: {tx}"),
            1 => assert!(tx > center, "{position}: {tx}"),
            _ => assert!(tx < center && tx > x + 16.0, "{position}: {tx}"),
        }
    }
}

#[test]
fn an_auto_title_moves_to_the_bottom_when_an_edge_blocks_the_top() {
    let text =
        "flowchart TD\n  R --> A\n  subgraph G [A rather long group title]\n    A --> B\n  end\n";
    let svg = render(
        text,
        json!({ "groupTitlePosition": "auto" }),
        Roles::Flowchart,
    );
    let ([_, y, _, height], (_, ty)) = group_title(&svg, "G");
    assert!(ty > y + height / 2.0, "{ty}");
    // With room at the top left, `auto` keeps the title there.
    let svg = render(
        FLOWCHART,
        json!({ "groupTitlePosition": "auto" }),
        Roles::Flowchart,
    );
    let ([_, y, _, height], (_, ty)) = group_title(&svg, "G");
    assert!(ty < y + height / 2.0, "{ty}");
}

#[test]
fn a_namespace_title_below_its_classes_gets_its_own_row() {
    let text =
        "classDiagram\n  namespace Shop {\n    class Cart\n    class Item\n  }\n  Cart --> Item\n";
    let top = render(text, json!({}), Roles::Class);
    let bottom = render(
        text,
        json!({ "class": { "groupTitlePosition": "bottom-left" } }),
        Roles::Class,
    );
    let ([_, y, _, height], (_, ty)) = group_title(&bottom, "Shop");
    assert!(ty > y + height / 2.0, "{ty}");
    let ([_, _, _, top_height], _) = group_title(&top, "Shop");
    // The title row moves from the top to the bottom; the frame keeps room for it.
    assert!(height >= top_height - 1.0, "{height} against {top_height}");
}

#[test]
fn a_state_diagram_keeps_its_group_titles_on_the_top_border() {
    let text = "stateDiagram-v2\n  state Busy {\n    A --> B\n  }\n";
    let state = |position: Option<&str>| {
        let config = position.map_or_else(
            || json!({}),
            |position| json!({ "state": { "groupTitlePosition": position } }),
        );
        render(text, config, Roles::State)
    };
    let default = state(None);
    assert_eq!(state(Some("auto")), state(Some("top-left")));
    // A bottom position is not one a state diagram takes: it sets nothing.
    assert_eq!(state(Some("bottom-right")), default);
    assert_ne!(state(Some("top-right")), state(Some("top-left")));
}
