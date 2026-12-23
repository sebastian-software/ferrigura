//! Connectors (`docs/diagrams/flowchart.md#connectors`): with `elk.connectors`, the longest
//! edges of a dense flowchart are cut into an exit and an entry marker that link to each other.

use ferrigura_model::config::{MermaidConfig, defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::animation::Animation;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::flowchart;
use ferrigura_render::unified::Section;

/// Lays `extra` over `base`, key by key, into nested objects.
fn overlay(base: &mut Value, extra: serde_json::Value) {
    let (Some(map), serde_json::Value::Object(extra)) = (base.as_object_mut(), extra) else {
        return;
    };
    for (key, field) in extra {
        match map.get_mut(&key) {
            Some(inner) if field.is_object() && inner.as_object().is_some() => {
                overlay(inner, field);
            }
            _ => {
                map.insert(key, Value::from(field));
            }
        }
    }
}

/// Renders a flowchart in the default look with the given configuration, and the id `m`.
fn render_animated(config: serde_json::Value, text: &str, animation: Option<Animation>) -> String {
    let mut value = defaults();
    // The look of the default rendering, as its configuration layer sets it.
    overlay(&mut value, serde_json::json!({ "look": "neo" }));
    overlay(&mut value, config);
    let config: MermaidConfig = typed(&value).expect("a valid configuration");
    let globals = Globals::of(&config);
    let light = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
    let section = Section::of(&config);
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
    flowchart::render_with_animation(&ctx, animation).expect("renders")
}

fn render(config: serde_json::Value, text: &str) -> String {
    render_animated(config, text, None)
}

/// A CI pipeline whose failures all lead to one step far away.
const PIPELINE: &str = "flowchart LR
  Push[Push commit] --> Lint[Lint]
  Push --> Build[Build]
  Build --> Unit[Unit tests]
  Build --> Docs[Build docs]
  Unit --> Integration[Integration tests]
  Integration --> E2E[End-to-end tests]
  Lint --> Gate{All green?}
  E2E --> Gate
  Docs --> Gate
  Gate -->|no| Notify[Notify author]
  Gate -->|yes| Package[Package]
  Package --> Sign[Sign artifacts]
  Sign --> Staging[Deploy to staging]
  Staging --> Smoke[Smoke tests]
  Smoke --> Approve{Approved?}
  Approve -->|no| Rollback[Roll back staging]
  Approve -->|yes| Canary[Canary 5%]
  Canary --> Metrics{Metrics ok?}
  Metrics -->|no| RollbackProd[Roll back canary]
  Metrics -->|yes| Prod[Full rollout]
  Prod --> Tag[Tag release]
  Tag --> Changelog[Publish changelog]
  Lint -->|fails| Notify
  Build -->|fails| Notify
  Rollback --> Notify
  RollbackProd --> Notify
  Smoke -->|fails| Notify
  Changelog --> Notify
  Notify --> Done([Done])
";

fn on() -> serde_json::Value {
    serde_json::json!({ "elk": { "connectors": true } })
}

#[test]
fn without_the_setting_nothing_is_cut() {
    let plain = render(serde_json::json!({}), PIPELINE);
    assert!(!plain.contains("connector"));
    assert_eq!(
        plain,
        render(
            serde_json::json!({ "elk": { "connectors": false } }),
            PIPELINE
        )
    );
}

#[test]
fn the_long_edges_to_one_step_share_a_connector() {
    let svg = render(on(), PIPELINE);
    // Every failure ends at an exit marker of the letter that names the notify step.
    let exits = svg.matches("<title>B: to Notify author</title>").count();
    assert!(exits >= 3, "{exits} exits to Notify author");
    assert!(svg.contains("<title>B: from "));
    // Each marker links to the other, and the target of each link is in the drawing.
    for link in svg.split("xlink:href=\"#").skip(1) {
        let target = &link[..link.find('"').unwrap()];
        assert!(
            svg.contains(&format!("id=\"{target}\"")),
            "no element {target}"
        );
    }
    // The labels of the cut edges stay on the way to their exit markers.
    assert!(svg.contains(">fails<"));
    // The markers are styled, and the tags point along the flow, to the right.
    assert!(svg.contains(".node.connector.connector-exit polygon{fill:var(--lineColor);}"));
    assert!(!svg.contains(" title=\"B: "));
}

#[test]
fn connectors_animate_like_nodes_and_edges() {
    let svg = render_animated(on(), PIPELINE, Some(Animation::new(1.0).unwrap()));
    assert!(svg.contains("connector-exit"));
}

#[test]
fn the_classic_look_and_small_diagrams_have_no_connectors() {
    let classic = render(
        serde_json::json!({ "look": "classic", "elk": { "connectors": true } }),
        PIPELINE,
    );
    assert!(!classic.contains("connector"));
    let small = render(on(), "flowchart TD\n  A --> B --> C\n  C --> A\n");
    assert!(!small.contains("connector"));
}
