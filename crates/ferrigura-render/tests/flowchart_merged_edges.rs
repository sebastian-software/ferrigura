//! Merged edges of the default rendering (`docs/diagrams/flowchart.md#merged-edges`): the edges
//! that meet one side of a node alike share a port in the layout and draw their shared line once.

use ferrigura_jsmath::hypot;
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

/// The `d` of the path of the edge with the given id.
fn path_of<'a>(svg: &'a str, id: &str) -> &'a str {
    let tag = format!("id=\"m-{id}\"");
    let at = svg.find(&tag).unwrap_or_else(|| panic!("no path {id}"));
    let start = svg[..at].rfind("<path").expect("a path element");
    let element = &svg[start..];
    let d = element.find(" d=\"").expect("a d attribute") + 4;
    let end = element[d..].find('"').expect("the end of d") + d;
    &element[d..end]
}

/// The element of the path of the edge with the given id.
fn element_of<'a>(svg: &'a str, id: &str) -> &'a str {
    let tag = format!("id=\"m-{id}\"");
    let at = svg.find(&tag).unwrap_or_else(|| panic!("no path {id}"));
    let start = svg[..at].rfind("<path").expect("a path element");
    let end = svg[start..].find('>').expect("the end of the element") + start;
    &svg[start..=end]
}

/// A straight run of a path, from one point to another.
type Run = ((f64, f64), (f64, f64));

/// The straight runs of a path: its `M` and `L` steps, each from where the path stood. A `Q` turn
/// moves the pen without a run.
fn runs(d: &str) -> Vec<Run> {
    let mut out = Vec::new();
    let mut at = (0.0, 0.0);
    let numbers = |text: &str| -> Vec<f64> {
        text.split([',', ' '])
            .filter(|part| !part.is_empty())
            .map(|part| part.parse().expect("a number"))
            .collect()
    };
    let mut rest = d;
    while let Some(command) = rest.chars().next() {
        let next = rest[1..]
            .find(['M', 'L', 'Q'])
            .map_or(rest.len(), |at| at + 1);
        let values = numbers(&rest[1..next]);
        match command {
            'M' => at = (values[0], values[1]),
            'L' => {
                let to = (values[0], values[1]);
                out.push((at, to));
                at = to;
            }
            'Q' => at = (values[2], values[3]),
            other => panic!("unexpected command {other}"),
        }
        rest = &rest[next..];
    }
    out
}

/// The point where a path ends.
fn end_of(d: &str) -> (f64, f64) {
    let values: Vec<f64> = d
        .rsplit(['M', 'L', 'Q'])
        .next()
        .expect("a last step")
        .split([',', ' '])
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().expect("a number"))
        .collect();
    (values[values.len() - 2], values[values.len() - 1])
}

/// Whether a point lies on one of the runs.
fn on_runs(point: (f64, f64), runs: &[Run]) -> bool {
    runs.iter().any(|&((ax, ay), (bx, by))| {
        let within = |p: f64, a: f64, b: f64| p >= a.min(b) - 0.01 && p <= a.max(b) + 0.01;
        let across = (bx - ax).mul_add(point.1 - ay, -((by - ay) * (point.0 - ax)));
        across.abs() < 0.01 * hypot(bx - ax, by - ay).max(1.0)
            && within(point.0, ax, bx)
            && within(point.1, ay, by)
    })
}

/// The length two straight runs share, where they lie on one line.
fn overlap(a: Run, b: Run) -> f64 {
    let ((ax, ay), (bx, by)) = a;
    let ((cx, cy), (dx, dy)) = b;
    if (ax - bx).abs() < 0.01 && (cx - dx).abs() < 0.01 && (ax - cx).abs() < 0.01 {
        (ay.max(by).min(cy.max(dy)) - ay.min(by).max(cy.min(dy))).max(0.0)
    } else if (ay - by).abs() < 0.01 && (cy - dy).abs() < 0.01 && (ay - cy).abs() < 0.01 {
        (ax.max(bx).min(cx.max(dx)) - ax.min(bx).max(cx.min(dx))).max(0.0)
    } else {
        0.0
    }
}

const FAN: &str = "flowchart TB\n  a[Web] --> s[Gateway]\n  b[Mobile] --> s\n  c[Partner API] --> s\n  \
                   s --> d[Orders]\n  s --> e[Billing]\n  s --> f[Search]\n  d --> g[(Database)]\n  \
                   e --> g\n  f --> g\n";

const EDGES: [&str; 9] = [
    "L_a_s_0", "L_b_s_0", "L_c_s_0", "L_s_d_0", "L_s_e_0", "L_s_f_0", "L_d_g_0", "L_e_g_0",
    "L_f_g_0",
];

#[test]
fn edges_into_one_side_share_one_arrowhead_and_every_edge_keeps_its_path() {
    let merged = render(serde_json::json!({}), FAN);
    assert_eq!(merged.matches("data-et=\"edge\"").count(), 9);
    for id in EDGES {
        path_of(&merged, id);
    }
    // One arrowhead into the gateway, one into the database, and one each into the three
    // services: the edges out of the gateway split before their ends.
    assert_eq!(merged.matches("marker-end=").count(), 5);
}

#[test]
fn the_members_of_a_group_end_on_the_line_their_lead_draws() {
    let merged = render(serde_json::json!({}), FAN);
    for group in [
        ["L_a_s_0", "L_b_s_0", "L_c_s_0"],
        ["L_d_g_0", "L_e_g_0", "L_f_g_0"],
    ] {
        let leads: Vec<&str> = group
            .iter()
            .copied()
            .filter(|id| element_of(&merged, id).contains("marker-end="))
            .collect();
        let [lead] = leads.as_slice() else {
            panic!("one lead in {group:?}, got {leads:?}");
        };
        let trunk = runs(path_of(&merged, lead));
        for id in group.iter().filter(|id| *id != lead) {
            let end = end_of(path_of(&merged, id));
            assert!(on_runs(end, &trunk), "{id} ends at {end:?}, off {lead}");
        }
    }
}

#[test]
fn a_shared_line_is_painted_once() {
    let merged = render(serde_json::json!({}), FAN);
    let paths: Vec<Vec<_>> = EDGES.iter().map(|id| runs(path_of(&merged, id))).collect();
    for (i, a) in paths.iter().enumerate() {
        for b in &paths[i + 1..] {
            for &run in a {
                for &other in b {
                    assert!(overlap(run, other) < 0.5, "{run:?} and {other:?} overlap");
                }
            }
        }
    }
}

#[test]
fn labeled_and_differently_styled_edges_keep_their_own_ends() {
    let text = "flowchart TB\n  a --> t\n  b -->|label| t\n  c -.-> t\n  d ==> t\n  e --> t\n  \
                f --> t\n  linkStyle 5 stroke:#d33\n";
    let merged = render(serde_json::json!({}), text);
    // Only `a` and `e` merge: the labeled, dotted, thick and red edges keep their arrowheads.
    assert_eq!(merged.matches("marker-end=").count(), 5);
    let ids = ["L_a_t_0", "L_e_t_0"];
    let with_arrow = ids
        .iter()
        .filter(|id| element_of(&merged, id).contains("marker-end="))
        .count();
    assert_eq!(with_arrow, 1);
    for id in ["L_b_t_0", "L_c_t_0", "L_d_t_0", "L_f_t_0"] {
        assert!(element_of(&merged, id).contains("marker-end="), "{id}");
    }
    // The red edge keeps its own style.
    assert!(element_of(&merged, "L_f_t_0").contains("stroke:#d33"));
}

#[test]
fn the_option_turns_merging_off_and_the_classic_look_leaves_it_to_elk() {
    let off = render(serde_json::json!({ "elk": { "mergeEdges": false } }), FAN);
    assert_eq!(off.matches("marker-end=").count(), 9);
    assert_ne!(off, render(serde_json::json!({}), FAN));
    let classic = render(serde_json::json!({ "look": "classic" }), FAN);
    assert_eq!(classic.matches("marker-end=").count(), 9);
    assert_eq!(
        classic,
        render(
            serde_json::json!({ "look": "classic", "elk": { "mergeEdges": false } }),
            FAN
        )
    );
    // `true` in the default look is the default.
    assert_eq!(
        render(serde_json::json!({ "elk": { "mergeEdges": true } }), FAN),
        render(serde_json::json!({}), FAN)
    );
    // `true` in the classic look hands the merging to ELK, which draws every edge whole.
    let elk = render(
        serde_json::json!({ "look": "classic", "elk": { "mergeEdges": true } }),
        FAN,
    );
    assert_eq!(elk.matches("marker-end=").count(), 9);
    assert_ne!(elk, classic);
}

#[test]
fn cyclic_edges_and_parallel_edges_are_not_merged() {
    let text = "flowchart TB\n  a --> t\n  b --> t\n  t --> a\n  c --> u\n  c --> u\n";
    let merged = render(serde_json::json!({}), text);
    assert_eq!(merged.matches("marker-end=").count(), 5);
}

#[test]
fn merged_edges_animate_and_hop() {
    let text = "flowchart LR\n  a --> t\n  b --> t\n  c --> t\n  x --> y\n  a --> y\n";
    let animated = render_animated(
        serde_json::json!({ "lineHops": "arc" }),
        text,
        Some(Animation::new(1.0).unwrap()),
    );
    for id in ["L_a_t_0", "L_b_t_0", "L_c_t_0", "L_x_y_0", "L_a_y_0"] {
        path_of(&animated, id);
    }
    // One arrowhead into `t`, one into `y`.
    assert_eq!(animated.matches("marker-end=").count(), 2);
}

#[test]
fn merged_edges_cross_the_frame_of_a_subgraph() {
    let text = "flowchart TB\n  a --> s\n  b --> s\n  subgraph G\n    s --> w1\n    s --> w2\n    \
                w1 --> q\n    w2 --> q\n  end\n  q --> r\n  w2 --> r\n";
    let merged = render(serde_json::json!({}), text);
    assert_eq!(merged.matches("data-et=\"edge\"").count(), 8);
    assert!(merged.matches("marker-end=").count() < 8);
}

#[test]
fn every_direction_merges() {
    for direction in ["TB", "BT", "LR", "RL"] {
        let text = format!("flowchart {direction}\n  a --> t\n  b --> t\n  c --> t\n");
        let merged = render(serde_json::json!({}), &text);
        assert_eq!(merged.matches("marker-end=").count(), 1, "{direction}");
    }
}

/// The center of the node with the given id, from its group's `translate`.
fn center_of(svg: &str, id: &str) -> (f64, f64) {
    let tag = format!("id=\"m-flowchart-{id}-");
    let at = svg.find(&tag).unwrap_or_else(|| panic!("no node {id}"));
    let element = &svg[at..];
    let from = element.find("translate(").expect("a translate") + "translate(".len();
    let to = element[from..].find(')').expect("the end of translate") + from;
    let values: Vec<f64> = element[from..to]
        .split([',', ' '])
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().expect("a number"))
        .collect();
    (values[0], values[1])
}

#[test]
fn a_line_shared_by_several_sources_reaches_each_of_their_targets() {
    // Every source has two targets, and every target two sources, but no source reaches every
    // target: one bus from A, B and C to D, E and F would claim A reaches F. Each edge joins one
    // group at most, so each target gets one arrowhead and each source leaves on its own lines.
    let text = "flowchart TD\n  A --> D\n  A --> E\n  B --> D\n  B --> F\n  C --> E\n  C --> F\n";
    let merged = render(serde_json::json!({}), text);
    assert_eq!(merged.matches("marker-end=").count(), 3);
    let starts: Vec<_> = ["L_A_D_0", "L_A_E_0"]
        .iter()
        .map(|id| runs(path_of(&merged, id))[0].0)
        .collect();
    assert_ne!(starts[0], starts[1]);

    // Where every source reaches every target, one line is the truth.
    let complete = "flowchart TD\n  A --> D\n  A --> E\n  B --> D\n  B --> E\n";
    assert_eq!(
        render(serde_json::json!({}), complete)
            .matches("marker-end=")
            .count(),
        2
    );
}

#[test]
fn siblings_that_share_a_port_keep_the_order_of_the_text() {
    let text =
        "flowchart TB\n  a --> a1 & a2 & a3 & a4\n  b --> b1 & b2\n  b2 --> b3\n  b1 --> b4\n";
    let merged = render(serde_json::json!({}), text);
    let places: Vec<f64> = ["a1", "a2", "a3", "a4"]
        .iter()
        .map(|id| center_of(&merged, id).0)
        .collect();
    assert!(
        places.windows(2).all(|pair| pair[0] < pair[1]),
        "{places:?}"
    );
    for (index, id) in ["L_a_a1_0", "L_a_a2_0", "L_a_a3_0", "L_a_a4_0"]
        .iter()
        .enumerate()
    {
        let end = end_of(path_of(&merged, id));
        assert!((end.0 - places[index]).abs() < 1.0, "{id} ends at {end:?}");
    }
}

#[test]
fn a_small_node_keeps_its_arrowhead_on_its_border() {
    let text = "flowchart TB\n  a[Rounded] --> s((Start))\n  b --> e@{ shape: stop }\n  \
                a --> e\n  s --> e\n";
    let merged = render(serde_json::json!({}), text);
    let center = center_of(&merged, "e");
    let leads: Vec<_> = ["L_a_e_0", "L_b_e_0", "L_s_e_0"]
        .iter()
        .filter(|id| element_of(&merged, id).contains("marker-end="))
        .map(|id| path_of(&merged, id))
        .collect();
    assert_eq!(leads.len(), 1);
    // The line comes down onto the stop circle from above and ends there; it does not run into
    // the circle and turn back to its border.
    let (from, to) = *runs(leads[0]).last().expect("a last run");
    assert!(
        (from.0 - to.0).abs() < 0.01 && from.1 < to.1,
        "{from:?} to {to:?}"
    );
    assert!(to.1 < center.1, "{to:?} against {center:?}");
}
