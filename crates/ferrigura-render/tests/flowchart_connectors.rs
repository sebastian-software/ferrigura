//! Connectors (`docs/diagrams/flowchart.md#connectors`): every edge into an airport, a node marked
//! `connector: true`, and an edge marked so, are cut into markers that link across the drawing and
//! stand beside their nodes. With `elk.connectors`, the automatic choice makes airports too.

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
fn without_marks_or_the_setting_nothing_is_cut() {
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

/// Asserts that the target of every link in the drawing is in it.
fn assert_links_land(svg: &str) {
    for link in svg.split("xlink:href=\"#").skip(1) {
        let target = &link[..link.find('"').unwrap()];
        assert!(
            svg.contains(&format!("id=\"{target}\"")),
            "no element {target}"
        );
    }
}

#[test]
fn every_edge_into_an_airport_flies() {
    let svg = render(
        serde_json::json!({}),
        &format!("{PIPELINE}  Notify@{{ connector: true }}\n"),
    );
    // Seven sources, seven tags with the airport's name, each a link to the airport.
    assert_eq!(svg.matches("<title>to Notify author</title>").count(), 7);
    assert_eq!(svg.matches("connector-exit connector-name\"").count(), 7);
    assert!(svg.contains("<title>Notify author: from All green?, Lint, Build, "));
    assert!(svg.contains(" connector-airport\""));
    assert!(!svg.contains("connector connector-entry"));
    assert_links_land(&svg);
    // The labels of the cut edges stay on the way to their tags; the edge out of the airport stays.
    assert!(svg.contains(">fails<"));
    assert!(route_length(&svg, "L_Notify_Done_0") < 100.0);
    for id in ["L_Lint_Notify_0", "L_Build_Notify_0", "L_Smoke_Notify_0"] {
        let stub = route_length(&svg, id);
        assert!(stub <= 50.0, "{id}: {stub}");
    }
    assert!(svg.contains(".node.connector.connector-exit .label text,"));
}

#[test]
fn an_airport_read_by_letters_has_one_entry_marker() {
    let svg = render(
        serde_json::json!({}),
        &format!("{PIPELINE}  Notify@{{ connector: letter }}\n"),
    );
    assert_eq!(svg.matches("<title>A: to Notify author</title>").count(), 7);
    assert_eq!(svg.matches("<title>A: from ").count(), 1);
    assert!(!svg.contains(" connector-airport\""));
    assert_links_land(&svg);
    assert!(route_length(&svg, "L_Gate_Notify_0-entry") <= 16.5);
    let lettered = render(
        serde_json::json!({}),
        &format!("{PIPELINE}  Notify@{{ connector: N }}\n"),
    );
    assert!(lettered.contains("<title>N: to Notify author</title>"));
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
fn a_marked_edge_shows_its_text_and_false_takes_the_mark_back() {
    let marked = SUPPORT.replace("connector: true", "connector: \"R\"");
    let svg = render(serde_json::json!({}), &marked);
    assert!(svg.contains("<title>R: to Category?</title>"));
    assert!(svg.contains("m-connector-entry-R"));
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
fn the_classic_look_draws_marks_whole() {
    let svg = render(
        serde_json::json!({ "look": "classic" }),
        &format!("{SUPPORT}  Close@{{ connector: true }}\n"),
    );
    assert!(!svg.contains("connector"));
}

#[test]
fn a_mark_on_a_subgraph_is_ignored() {
    let text =
        "flowchart TD\n  A --> G\n  B --> G\n  subgraph G\n    C\n  end\n  G@{ connector: true }\n";
    let svg = render(serde_json::json!({}), text);
    assert!(!svg.contains("connector"));
}

#[test]
fn an_airport_apart_stands_in_a_corner_of_the_drawing() {
    // The airport and the step after it stand apart from the flow, on the side its tags point to:
    // to the right of the flow in a drawing from left to right's terms, below it.
    let svg = render(
        serde_json::json!({}),
        &format!("{PIPELINE}  Notify@{{ connector: true }}\n"),
    );
    let (_, notify_y) = places(&svg, "flowchart-Notify")[0];
    let (_, push_y) = places(&svg, "flowchart-Push")[0];
    assert!(notify_y > push_y, "{notify_y} {push_y}");
    // From top to bottom, to the right of the drawing at its top.
    let tb = "flowchart TB\n  A --> B --> C --> D --> E\n  A --> L\n  B --> L\n  C --> L\n  D --> L\n  L@{ connector: true }\n";
    let svg = render(serde_json::json!({}), tb);
    let (lx, ly) = places(&svg, "flowchart-L")[0];
    let (ax, ay) = places(&svg, "flowchart-A")[0];
    assert!(lx > ax && ly <= ay + 1.0, "L at {lx},{ly}; A at {ax},{ay}");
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
fn a_drawing_without_an_airport_keeps_every_edge() {
    assert_eq!(
        render(on(), ONBOARDING),
        render(serde_json::json!({}), ONBOARDING)
    );
}

#[test]
fn connectors_animate_like_nodes_and_edges() {
    let svg = render_animated(
        serde_json::json!({}),
        &format!("{PIPELINE}  Notify@{{ connector: true }}\n"),
        Some(Animation::new(1.0).unwrap()),
    );
    assert!(svg.contains("connector-exit"));
}

#[test]
fn the_classic_look_and_small_diagrams_have_no_automatic_airports() {
    let classic = render(
        serde_json::json!({ "look": "classic", "elk": { "connectors": true } }),
        PIPELINE,
    );
    assert!(!classic.contains("connector"));
    let small = "flowchart TD\n  A --> S\n  A --> B --> C --> D\n  B --> S\n  C --> S\n  D --> S\n";
    assert_eq!(render(on(), small), render(serde_json::json!({}), small));
}

#[test]
fn two_airports_read_each_their_own_way() {
    let text = format!(
        "{PIPELINE}  Lint --> Log[(Log)]\n  Build --> Log\n  Smoke --> Log\n  Notify@{{ connector: letter }}\n  Log@{{ connector: name }}\n"
    );
    let svg = render(serde_json::json!({}), &text);
    assert_eq!(svg.matches("<title>A: to Notify author</title>").count(), 7);
    assert_eq!(svg.matches("<title>to Log</title>").count(), 3);
    assert_links_land(&svg);
}

/// Services that all report to one metrics store, from every layer of the drawing.
const METRICS: &str = "flowchart LR
  Edge[Edge proxy] --> Auth[Auth]
  Edge --> Users[Users]
  Edge --> Cart[Cart]
  Edge --> Search[Search]
  Auth --> Tokens[Tokens]
  Users --> Profiles[Profiles]
  Users --> Prefs[Preferences]
  Cart --> Pricing[Pricing]
  Cart --> Stock[Stock]
  Pricing --> Tax[Tax]
  Pricing --> Promo[Promotions]
  Search --> Ranker[Ranker]
  Ranker --> Index[Index]
  Stock --> Supplier[Supplier API]
  Auth -.-> M[(Metrics)]
  Users -.-> M
  Cart -.-> M
  Search -.-> M
  Tokens -.-> M
  Profiles -.-> M
  Prefs -.-> M
  Pricing -.-> M
  Stock -.-> M
  Tax -.-> M
  Promo -.-> M
  Ranker -.-> M
  Index -.-> M
  Supplier -.-> M
  M --> Dash[Dashboards]
";

#[test]
fn the_automatic_choice_tries_its_candidates_and_keeps_its_links() {
    // Whatever the choice keeps, every marker links to one in the drawing.
    for text in [PIPELINE, METRICS] {
        let svg = render(on(), text);
        assert_links_land(&svg);
    }
    // A hand airport is cut first, and stays whatever the choice adds.
    let text = format!(
        "{PIPELINE}  Lint --> Log[(Log)]\n  Build --> Log\n  Smoke --> Log\n  Log@{{ connector: true }}\n"
    );
    let svg = render(on(), &text);
    assert_eq!(svg.matches("<title>to Log</title>").count(), 3);
    assert_links_land(&svg);
}

#[test]
fn an_airport_in_a_subgraph_moves_with_it() {
    let text = "flowchart TB
  Upload([Upload file]) --> Scan[Virus scan]
  Scan --> Parse[Parse document]
  Parse --> Extract[Extract fields]
  Extract --> Match{Customer known?}
  Match -->|yes| Attach[Attach to account]
  Match -->|no| Create[Create account]
  Create --> Attach
  Attach --> Notify[Notify customer]
  Notify --> Archive([Archived])
  subgraph Platform [Platform services]
    direction TB
    Errors[Error handler] --> Retry[Retry queue]
    Retry --> DeadLetter[(Dead letters)]
  end
  Scan -->|infected| Errors
  Parse -->|unreadable| Errors
  Extract -->|missing fields| Errors
  Create -->|duplicate| Errors
  Notify -->|bounced| Errors
  Errors@{ connector: name }
";
    let svg = render(serde_json::json!({}), text);
    assert_eq!(svg.matches("<title>to Error handler</title>").count(), 5);
    assert_links_land(&svg);
    // The subgraph stands beside the flow, to the right of its first step.
    let (ex, _) = places(&svg, "flowchart-Errors")[0];
    let (ux, _) = places(&svg, "flowchart-Upload")[0];
    assert!(ex > ux, "Errors at {ex}; Upload at {ux}");
}
