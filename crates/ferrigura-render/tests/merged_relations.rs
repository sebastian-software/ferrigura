//! Merged edges in the state, class and ER diagrams (`docs/diagrams/flowchart.md#merged-edges`):
//! alike transitions and relations share a port and draw their shared line once, as the edges of a
//! flowchart do.

use ferrigura_model::config::{MermaidConfig, defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::unified::Section;
use ferrigura_render::{class, er, state};

/// Renders the diagram in the default look.
fn render(text: &str, merge: bool) -> String {
    let mut value = defaults();
    let map = value.as_object_mut().expect("an object");
    map.insert("look".to_owned(), Value::String("neo".to_owned()));
    if !merge {
        let off = serde_json::json!({ "mergeEdges": false });
        map.insert("elk".to_owned(), Value::from(off));
    }
    let config: MermaidConfig = typed(&value).expect("a valid configuration");
    let globals = Globals::of(&config);
    let light = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
    let section = Section::of(&config);
    macro_rules! draw {
        ($module:ident) => {{
            let diagram = ferrigura_syntax::$module::parse(text).expect("parses");
            $module::render(&Context {
                fonts: None,
                diagram: &diagram,
                section: &section,
                globals: &globals,
                theme: ThemeView {
                    light: &light,
                    dark: None,
                },
                id: "m",
            })
            .expect("renders")
        }};
    }
    match text.split_whitespace().next() {
        Some("classDiagram") => draw!(class),
        Some("erDiagram") => draw!(er),
        _ => draw!(state),
    }
}

/// How many markers the edges of the diagram carry: at their starts, and at their ends.
fn markers(text: &str, merge: bool) -> (usize, usize) {
    let svg = render(text, merge);
    let count = |attribute: &str| svg.matches(attribute).count();
    (count("marker-start=\""), count("marker-end=\""))
}

#[test]
fn transitions_into_one_state_share_an_arrowhead() {
    let text = "stateDiagram-v2\n  Idle --> Done\n  Busy --> Done\n  Late --> Done\n";
    assert_eq!(markers(text, false), (0, 3));
    assert_eq!(markers(text, true), (0, 1));
    // A label keeps a transition apart.
    let labeled = text.replace("Late --> Done", "Late --> Done : give up");
    assert_eq!(markers(&labeled, true), (0, 2));
}

#[test]
fn the_bar_of_a_fork_keeps_an_arrowhead_for_each_line() {
    let text = "stateDiagram-v2\n  state bar <<join>>\n  A --> bar\n  B --> bar\n  bar --> C\n";
    assert_eq!(markers(text, true), (0, 3));
}

#[test]
fn the_parts_of_a_class_share_a_diamond() {
    let text = "classDiagram\n  Car *-- Engine\n  Car *-- Wheel\n  Car o-- Driver\n";
    assert_eq!(markers(text, false), (3, 0));
    assert_eq!(markers(text, true), (2, 0));
    // A cardinality keeps a relation apart.
    let counted = text.replace("Car *-- Wheel", "Car \"1\" *-- \"4\" Wheel");
    assert_eq!(markers(&counted, true), (3, 0));
}

#[test]
fn relations_with_cardinalities_have_room_side_by_side() {
    let mut text = "classDiagram\n  direction LR\n".to_owned();
    for part in ["B", "C", "D", "E"] {
        text += &format!("  A \"1\" *-- \"2\" {part}\n");
    }
    let svg = render(&text, true);
    let mut starts: Vec<f64> = svg
        .split("<path d=\"M")
        .skip(1)
        .filter(|path| {
            path.split('>')
                .next()
                .is_some_and(|tag| tag.contains("marker-start"))
        })
        .map(|path| {
            let y = path.split([',', 'L', 'Q']).nth(1).expect("a start");
            y.parse().expect("a number")
        })
        .collect();
    starts.sort_by(f64::total_cmp);
    assert_eq!(starts.len(), 4, "{svg}");
    assert!(
        starts.windows(2).all(|pair| pair[1] - pair[0] > 19.9),
        "{starts:?}"
    );
}

#[test]
fn the_notes_of_a_state_keep_a_connector_each() {
    let text = "stateDiagram-v2\n  B --> A\n  note right of A : one\n  note right of A : two\n";
    let svg = render(text, true);
    assert_eq!(svg.matches("note-edge\"").count(), 2, "{svg}");
    assert_eq!(svg, render(text, false));
}

#[test]
fn a_class_named_like_the_notes_changes_nothing() {
    let text = "stateDiagram-v2\n  A --> B\n  A --> C\n  Z --> A\n  class B,C TOKEN\n";
    let [plain, alike] = ["other", "custom-statediagram-note-style"]
        .map(|name| render(&text.replace("TOKEN", name), true).replace(name, "TOKEN"));
    assert_eq!(plain, alike);
}

#[test]
fn a_note_or_a_loop_at_a_choice_is_no_branch() {
    let text = "stateDiagram-v2\n  state c <<choice>>\n  c --> A\n  c --> B\n  c --> D\n";
    for beside in [
        "",
        "  note left of c : hi\n",
        "  note right of c : hi\n",
        "  c --> c\n",
    ] {
        let svg = render(&format!("{text}{beside}"), true);
        // The branches end in an arrowhead, the connector of the note does not. Each starts at a
        // place of its own, so none draws the shared line again.
        let mut starts: Vec<&str> = svg
            .split("<path d=\"M")
            .skip(1)
            .filter(|path| {
                path.split('>')
                    .next()
                    .is_some_and(|tag| tag.contains("marker-end"))
            })
            .filter_map(|path| path.split('L').next())
            .collect();
        let count = 3 + usize::from(beside.contains("-->"));
        assert_eq!(starts.len(), count, "{svg}");
        starts.sort_unstable();
        starts.dedup();
        assert_eq!(starts.len(), count, "{beside}: {starts:?}");
    }
}

#[test]
fn relationships_with_the_same_cardinalities_share_them() {
    let text = "erDiagram\n  SHOP ||--o{ ORDER : \"\"\n  SHOP ||--o{ ITEM : \"\"\n  \
                SHOP ||--|{ STAFF : \"\"\n";
    assert_eq!(markers(text, false), (3, 3));
    // Each keeps the marker at its far end.
    assert_eq!(markers(text, true), (2, 3));
}
