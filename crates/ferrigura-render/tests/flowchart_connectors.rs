//! Connectors (`docs/diagrams/flowchart.md#connectors`): an edge marked `connector: true`, and with
//! `elk.connectors` the edges whose cut clearly pays, are cut into an exit and an entry marker that
//! link to each other and stand beside their nodes.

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
    let exits = svg.matches("<title>A: to Notify author</title>").count();
    assert!(exits >= 3, "{exits} exits to Notify author");
    assert!(svg.contains("<title>A: from "));
    // The setting cuts nothing else: one letter.
    assert!(!svg.contains("connector-entry-B"));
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
    assert!(!svg.contains(" title=\"A: "));
    // Every marker stands beside its node: the stubs are short, the labelled ones as long as their
    // labels.
    for id in ["L_Lint_Notify_0", "L_Build_Notify_0", "L_Smoke_Notify_0"] {
        let stub = route_length(&svg, id);
        assert!(stub <= 50.0, "{id}: {stub}");
    }
    for id in ["L_Rollback_Notify_0", "L_Gate_Notify_0-entry"] {
        let stub = route_length(&svg, id);
        assert!(stub <= 16.5, "{id}: {stub}");
    }
}

/// The length of the route of the edge `id`, from its `data-points`.
fn route_length(svg: &str, id: &str) -> f64 {
    use base64::Engine as _;
    let key = format!("data-id=\"{id}\" data-points=\"");
    let at = svg.find(&key).unwrap_or_else(|| panic!("no edge {id}")) + key.len();
    let encoded = &svg[at..at + svg[at..].find('"').unwrap()];
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    let points: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
    let xy = |p: &serde_json::Value| (p["x"].as_f64().unwrap(), p["y"].as_f64().unwrap());
    points
        .windows(2)
        .map(|pair| {
            let ((ax, ay), (bx, by)) = (xy(&pair[0]), xy(&pair[1]));
            ferrigura_jsmath::hypot(bx - ax, by - ay)
        })
        .sum()
}

/// The places of an element's group, by the end of its id: `(x, y)` of its `translate`.
fn places(svg: &str, id_end: &str) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for (at, _) in svg.match_indices("id=\"") {
        let rest = &svg[at + 4..];
        let id = &rest[..rest.find('"').unwrap()];
        let tag_start = svg[..at].rfind('<').unwrap();
        let tag = &svg[tag_start..at + 4 + rest.find('>').unwrap()];
        // A marker's place is on the link around it.
        let tag = if tag.starts_with("<g class=\"node connector") {
            &svg[svg[..tag_start].rfind("<a ").unwrap()..tag_start]
        } else {
            tag
        };
        let matches = id.ends_with(id_end)
            || id
                .rsplit_once('-')
                .is_some_and(|(head, n)| head.ends_with(id_end) && n.parse::<u32>().is_ok());
        if !matches {
            continue;
        }
        let Some(start) = tag.find("translate(") else {
            continue;
        };
        let inner = &tag[start + 10..];
        let inner = &inner[..inner.find(')').unwrap()];
        let (x, y) = inner.split_once(',').unwrap();
        out.push((x.trim().parse().unwrap(), y.trim().parse().unwrap()));
    }
    out
}

/// The distance between the node `node` and the nearest marker whose id ends in `marker`.
fn distance_to_marker(svg: &str, node: &str, marker: &str) -> f64 {
    let (x, y) = places(svg, &format!("flowchart-{node}"))[0];
    places(svg, &format!("connector-{marker}"))
        .into_iter()
        .map(|(mx, my)| ferrigura_jsmath::hypot(mx - x, my - y))
        .fold(f64::INFINITY, f64::min)
}

/// A support flow whose survey leads back to the triage, marked by hand.
const SUPPORT: &str = "flowchart TD
  New([Ticket opened]) --> Triage{Category?}
  Triage -->|billing| Billing[Billing queue]
  Triage -->|bug| Repro[Reproduce bug]
  Billing --> Pay[Issue refund]
  Repro --> Fix[Fix in next release]
  Fix --> Close([Ticket closed])
  Pay --> Close
  Close --> Survey[Send survey]
  Survey e2@-->|unhappy| Triage
  e2@{ connector: true }
";

#[test]
fn a_marked_edge_is_cut_without_the_setting() {
    let svg = render(serde_json::json!({}), SUPPORT);
    assert!(svg.contains("<title>A: to Category?</title>"));
    assert!(svg.contains("<title>A: from Send survey</title>"));
    // The label stays on the stub, and the markers stand beside their nodes.
    assert!(svg.contains(">unhappy<"));
    let stub = route_length(&svg, "e2");
    // As long as the label "unhappy" with a gap at both ends.
    assert!(stub <= 100.0, "{stub}");
    assert!(route_length(&svg, "e2-entry") <= 16.5);
    // A marker stands no farther from its node than its node's half size, its stub and itself.
    assert!(distance_to_marker(&svg, "Triage", "entry-A") < 120.0);
}

#[test]
fn a_marked_edge_shows_its_text_and_takes_the_first_letter() {
    let marked = SUPPORT.replace("connector: true", "connector: \"R\"");
    let svg = render(serde_json::json!({}), &marked);
    assert!(svg.contains("<title>R: to Category?</title>"));
    assert!(svg.contains("m-connector-entry-R"));
    // `false` takes the mark back, as an unknown key would leave it.
    let unmarked = SUPPORT.replace(
        "e2@{ connector: true }",
        "e2@{ connector: true }\n  e2@{ connector: false }",
    );
    assert_eq!(
        render(serde_json::json!({}), &unmarked),
        render(
            serde_json::json!({}),
            &SUPPORT.replace("  e2@{ connector: true }\n", "")
        )
    );
}

#[test]
fn the_classic_look_draws_a_marked_edge_whole() {
    let svg = render(serde_json::json!({ "look": "classic" }), SUPPORT);
    assert!(!svg.contains("connector"));
}

/// A sign-up flow with short loops only: nothing to cut.
const ONBOARDING: &str = "flowchart TD
  Start([Sign-up form]) --> Validate{Fields valid?}
  Validate -->|no| Fix[Show field errors]
  Fix --> Validate
  Validate -->|yes| Exists{Email known?}
  Exists -->|yes| Login[Offer login]
  Exists -->|no| Create[Create account]
  Create --> Verify[Send verification mail]
  Verify --> Wait{Link clicked?}
  Wait -->|expired| Resend[Resend mail]
  Resend --> Wait
  Wait -->|yes| Profile[Fill in profile]
  Profile --> Avatar[Upload avatar]
  Profile --> Skip[Skip avatar]
  Avatar --> Prefs[Choose preferences]
  Skip --> Prefs
  Prefs --> Team{Join a team?}
  Team -->|yes| Invite[Enter invite code]
  Invite --> Check{Code valid?}
  Check -->|no| Invite
  Check -->|yes| Welcome[Welcome tour]
  Team -->|no| Welcome
  Welcome --> Dashboard([Dashboard])
  Login --> Dashboard
";

#[test]
fn a_drawing_without_a_clear_gain_keeps_every_edge() {
    assert_eq!(
        render(on(), ONBOARDING),
        render(serde_json::json!({}), ONBOARDING)
    );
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

#[test]
fn a_marked_edge_goes_first_and_the_setting_adds_its_own() {
    let marked = PIPELINE.replace(
        "  Prod --> Tag[Tag release]",
        "  Prod e1@--> Tag[Tag release]\n  e1@{ connector: true }",
    );
    let svg = render(on(), &marked);
    assert!(svg.contains("<title>A: to Tag release</title>"));
    assert!(svg.contains("<title>B: to Notify author</title>"));
    assert!(!svg.contains("connector-entry-C"));
}

#[test]
fn three_marked_edges_leave_no_letter_to_the_setting() {
    let marked = format!(
        "{PIPELINE}  Approve e1@--> Smoke\n  Metrics e2@--> Canary\n  Tag e3@--> Prod\n  \
         e1@{{ connector: true }}\n  e2@{{ connector: true }}\n  e3@{{ connector: true }}\n"
    );
    let svg = render(on(), &marked);
    for (letter, target) in [
        ("A", "Smoke tests"),
        ("B", "Canary 5%"),
        ("C", "Full rollout"),
    ] {
        assert!(
            svg.contains(&format!("<title>{letter}: to {target}</title>")),
            "{letter}: {target}"
        );
    }
    assert!(!svg.contains("to Notify author</title>"));
}
