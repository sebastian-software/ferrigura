//! Merged edges of the default rendering (`docs/diagrams/flowchart.md#merged-edges`): the edges
//! that meet one side of a node alike share a port in the layout and draw their shared line once.

use ferrigura_jsmath::hypot;
use ferrigura_model::config::{MermaidConfig, defaults, typed};
use ferrigura_model::flowchart::FlowchartDiagram;
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::RenderError;
use ferrigura_render::animation::Animation;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::flowchart::{self, pilot};
use ferrigura_render::unified::data::{Edge, LayoutData, Node};
use ferrigura_render::unified::{Config, Section, pipeline};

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

/// Draws the parsed flowchart.
type Draw = fn(
    &Context<'_, FlowchartDiagram, Section<'_>>,
    Option<Animation>,
) -> Result<String, RenderError>;

/// Renders a flowchart in the default look with the given configuration, and the id `m`.
fn render_animated(config: serde_json::Value, text: &str, animation: Option<Animation>) -> String {
    render_by(flowchart::render_with_animation, config, text, animation)
}

fn render_by(
    draw: Draw,
    config: serde_json::Value,
    text: &str,
    animation: Option<Animation>,
) -> String {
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
    draw(&ctx, animation).expect("renders")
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
fn an_edge_without_another_on_its_side_keeps_its_own_ends() {
    // One edge alone, and a chain, whose nodes each meet one edge at a side.
    for (text, ids) in [
        ("flowchart TB\n  a --> b\n", vec!["L_a_b_0"]),
        (
            "flowchart TB\n  a --> b\n  b --> c\n",
            vec!["L_a_b_0", "L_b_c_0"],
        ),
    ] {
        let merged = render(serde_json::json!({}), text);
        for id in ids {
            assert!(element_of(&merged, id).contains("marker-end="), "{id}");
        }
        let unmerged = serde_json::json!({ "elk": { "mergeEdges": false } });
        assert_eq!(merged, render(unmerged, text));
    }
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

#[test]
fn the_edges_of_a_shared_port_name_their_nodes_after_the_layout() {
    let node = |id: &str| Node {
        id: id.to_owned(),
        dom_id: id.to_owned(),
        label: id.to_owned(),
        shape: "squareRect".to_owned(),
        ..Node::default()
    };
    let edge = |start: &str| Edge {
        id: format!("{start}-t"),
        start: start.to_owned(),
        end: "t".to_owned(),
        arrow_type_end: "arrow_point".to_owned(),
        ..Edge::default()
    };
    let data = LayoutData {
        direction: "TB".to_owned(),
        diagram_type: "flowchart".to_owned(),
        nodes: vec![node("a"), node("b"), node("t")],
        edges: vec![edge("a"), edge("b")],
        merge_edges: true,
        ..LayoutData::default()
    };
    let mut value = defaults();
    overlay(&mut value, serde_json::json!({ "look": "neo" }));
    let config: MermaidConfig = typed(&value).expect("a valid configuration");
    let globals = Globals::of(&config);
    let tokens = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
    let unified = Config {
        fonts: ferrigura_render::fonts::FontContext::bundled(),
        section: Section::of(&config),
        globals: &globals,
        theme: &tokens,
    };
    let mut measured = pipeline::measure(data, &unified).expect("measures");
    let stages = pipeline::lay_out(&mut measured, &unified).expect("lays out");
    let [first, second] = stages.input.edges.as_slice() else {
        panic!("two edges");
    };
    // The layout sees both edges end at one port, which is no node of the diagram.
    assert_eq!(first.targets, second.targets);
    assert_ne!(first.targets, ["t"]);
    let ends: Vec<_> = stages
        .output
        .edges
        .iter()
        .map(|edge| {
            assert_eq!(edge.targets, ["t"]);
            edge.sections[0].end_point.expect("an end")
        })
        .collect();
    assert_eq!(ends.len(), 2);
    assert_eq!(ends[0], ends[1]);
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

/// Every straight run of a drawing, with the edge it belongs to.
fn all_runs(svg: &str, ids: &[String]) -> Vec<(usize, Run)> {
    ids.iter()
        .enumerate()
        .flat_map(|(index, id)| {
            runs(path_of(svg, id))
                .into_iter()
                .map(move |run| (index, run))
        })
        .collect()
}

#[test]
fn a_fully_connected_line_is_painted_once_and_forks_without_hops() {
    for (direction, sources, link, targets) in [
        ("TD", "AB", "-.->", "DE"),
        ("LR", "ABC", "-.->", "DEF"),
        ("BT", "AB", "-.->", "DEF"),
        ("RL", "ABCG", "-.->", "DEF"),
        ("TD", "ABCG", "<-.->", "DEF"),
    ] {
        let list = |names: &str| {
            let names: Vec<String> = names.chars().map(String::from).collect();
            names.join(" & ")
        };
        let text = format!(
            "flowchart {direction}\n  {} {link} {}\n",
            list(sources),
            list(targets)
        );
        let svg = render(serde_json::json!({}), &text);
        let ids: Vec<String> = sources
            .chars()
            .flat_map(|from| targets.chars().map(move |to| format!("L_{from}_{to}_0")))
            .collect();
        assert_eq!(svg.matches("marker-end=").count(), targets.len(), "{text}");
        let starts = if link.starts_with('<') { sources } else { "" };
        assert_eq!(svg.matches("marker-start=").count(), starts.len(), "{text}");
        let drawn = all_runs(&svg, &ids);
        for (at, &(edge, run)) in drawn.iter().enumerate() {
            for &(other_edge, other) in &drawn[at + 1..] {
                assert!(
                    overlap(run, other) < 0.5,
                    "{} and {} both draw {run:?} in {text}",
                    ids[edge],
                    ids[other_edge]
                );
            }
        }
        // The dots stay dots: a hop would have rewritten the dash array.
        for id in &ids {
            let element = element_of(&svg, id);
            assert!(!path_of(&svg, id).contains('A'), "{element}");
            assert!(element.contains(" 2 2 2 2"), "{element}");
        }
        // One bus from the first stub to the last, without a gap.
        let across = usize::from(matches!(direction, "LR" | "RL"));
        let at = |point: (f64, f64)| {
            if across == 0 {
                point
            } else {
                (point.1, point.0)
            }
        };
        let mut bus: Vec<(f64, f64)> = drawn
            .iter()
            .map(|&(_, (from, to))| (at(from), at(to)))
            .filter(|(from, to)| (from.1 - to.1).abs() < 0.01)
            .map(|(from, to)| (from.0.min(to.0), from.0.max(to.0)))
            .collect();
        bus.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ends = bus.iter().map(|run| run.1).fold(f64::MIN, f64::max);
        let mut reached = bus[0].1;
        for &(from, to) in &bus {
            assert!(
                from <= reached + 0.5,
                "a gap from {reached} to {from} in {text}"
            );
            reached = reached.max(to);
        }
        assert!((reached - ends).abs() < 0.01);
    }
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

/// The radii of the hops (`A` commands) of a path.
fn hop_radii(d: &str) -> Vec<f64> {
    d.split('A')
        .skip(1)
        .map(|part| {
            part.split(',')
                .next()
                .and_then(|radius| radius.trim().parse().ok())
                .expect("a radius")
        })
        .collect()
}

#[test]
fn every_hop_of_a_merged_drawing_is_whole() {
    // The crossings of this diagram sit close to the corners and the joins of merged edges, where
    // the port's hops shrink.
    let text = "flowchart TD\n  A --> D\n  A --> E\n  B --> D\n  B --> F\n  C --> E\n  C --> F\n";
    for config in [
        serde_json::json!({ "lineHops": true }),
        serde_json::json!({ "lineHops": true, "flowchart": { "curve": "linear" } }),
    ] {
        let svg = render(config, text);
        let ids = [
            "L_A_D_0", "L_A_E_0", "L_B_D_0", "L_B_F_0", "L_C_E_0", "L_C_F_0",
        ];
        let radii: Vec<f64> = ids
            .iter()
            .flat_map(|id| hop_radii(path_of(&svg, id)))
            .collect();
        assert!(!radii.is_empty());
        assert!(radii.iter().all(|&radius| radius == 6.0), "{radii:?}");
    }
}

mod hops {
    //! The hops where merged edges take part, on hand-made geometry: the shared line runs down
    //! x = 0, and the line across it runs along y.
    use ferrigura_render::unified::geom::Point;
    use ferrigura_render::unified::line_jumps::{
        EdgeGeom, JumpStyle, LineJumpConfig, Rewrite, apply_jumps,
    };

    const ARC: LineJumpConfig = LineJumpConfig {
        jump_radius: 6.0,
        jump_style: JumpStyle::Arc,
    };

    fn line(id: &str, points: &[(f64, f64)], curve: &str) -> EdgeGeom {
        EdgeGeom {
            id: id.to_owned(),
            points: points.iter().map(|&(x, y)| Point::new(x, y)).collect(),
            curve: Some(curve.to_owned()),
            arrow_type_start: "none".to_owned(),
            arrow_type_end: "none".to_owned(),
            style: String::new(),
            corner_radius: ferrigura_render::style::EDGE_RADIUS,
            from_ends: true,
            joins: (false, false),
            line: None,
        }
    }

    fn merged(id: &str, points: &[(f64, f64)], joins: (bool, bool)) -> EdgeGeom {
        EdgeGeom {
            joins,
            line: Some(0),
            ..line(id, points, "rounded")
        }
    }

    fn rewritten(rewrites: &[Rewrite], index: usize) -> Option<&str> {
        rewrites
            .iter()
            .find(|rewrite| rewrite.index == index)
            .map(|rewrite| rewrite.d.as_str())
    }

    /// The lead down x = 0 from y = 0, a member that shares it from y = 100 and turns right at
    /// y = 60 (into a node, so its end joins), and a line across at `y`.
    fn fork(y: f64) -> Vec<EdgeGeom> {
        vec![
            merged("lead", &[(0.0, 0.0), (0.0, 100.0)], (false, false)),
            merged(
                "member",
                &[(40.0, 60.0), (0.0, 60.0), (0.0, 100.0)],
                (false, true),
            ),
            line("across", &[(-50.0, y), (50.0, y)], "linear"),
        ]
    }

    #[test]
    fn a_shared_line_is_crossed_once_whatever_runs_on_it() {
        let whole = Some("M-50,85 L-6,85 A6,6 0 0 1 6,85 L50,85");
        assert_eq!(rewritten(&apply_jumps(&fork(85.0), &ARC), 2), whole);
        // An edge of its own on the shared line, first, and the lead.
        let mut edges = fork(85.0);
        edges[1] = line("on", &[(0.0, 0.0), (0.0, 100.0)], "linear");
        edges.swap(0, 1);
        assert_eq!(rewritten(&apply_jumps(&edges, &ARC), 2), whole);
    }

    #[test]
    fn a_join_gives_its_corner_to_the_hop_beside_it() {
        // The hop at y = 75 bulges up, back over the join at y = 60: 15 less the arc and the
        // clearance of 4 leaves the corner 5.
        let rewrites = apply_jumps(&fork(75.0), &ARC);
        assert_eq!(rewritten(&rewrites, 1), Some("M40,60 L5,60 Q0,60 0,65"));
        // A gap does not bulge: the corner keeps clear of the crossing line only.
        let gap = LineJumpConfig {
            jump_style: JumpStyle::Gap,
            ..ARC
        };
        let rewrites = apply_jumps(&fork(75.0), &gap);
        assert_eq!(rewritten(&rewrites, 1), Some("M40,60 L11,60 Q0,60 0,71"));
        // Far enough away, the corner keeps its radius.
        assert_eq!(rewritten(&apply_jumps(&fork(90.0), &ARC), 1), None);
    }

    #[test]
    fn a_join_gives_way_to_a_hop_bulging_away_less() {
        // The member joins at y = 40 and shares the line up to y = 0; the hop at y = 30 bulges
        // up, away from the join.
        let edges = vec![
            merged("lead", &[(0.0, 0.0), (0.0, 100.0)], (false, false)),
            merged(
                "member",
                &[(40.0, 40.0), (0.0, 40.0), (0.0, 0.0)],
                (false, true),
            ),
            line("across", &[(-50.0, 30.0), (50.0, 30.0)], "linear"),
        ];
        let rewrites = apply_jumps(&edges, &ARC);
        assert_eq!(rewritten(&rewrites, 1), Some("M40,40 L6,40 Q0,40 0,34"));
    }

    #[test]
    fn a_fork_gives_way_to_a_hop_on_the_line_it_leaves() {
        // The lead runs right along y = 0 and hops at x = 60. The member shares the line from
        // `from` and leaves it down at x = 40.
        let edges = |from: f64| {
            vec![
                merged("lead", &[(0.0, 0.0), (100.0, 0.0)], (false, false)),
                merged(
                    "member",
                    &[(from, 0.0), (40.0, 0.0), (40.0, 50.0)],
                    (true, false),
                ),
                line("down", &[(60.0, -50.0), (60.0, 50.0)], "linear"),
            ]
        };
        let rewrites = apply_jumps(&edges(100.0), &ARC);
        assert_eq!(
            rewritten(&rewrites, 0),
            Some("M0,0 L54,0 A6,6 0 0 1 66,0 L100,0")
        );
        assert_eq!(rewritten(&rewrites, 1), Some("M50,0 Q40,0 40,10 L40,50"));
        // Past the fork, on the part the lead draws alone, the hop leaves the corner alone.
        assert_eq!(rewritten(&apply_jumps(&edges(0.0), &ARC), 1), None);
    }

    #[test]
    fn a_join_that_runs_straight_on_keeps_its_line() {
        let mut edges = fork(75.0);
        edges[1].points = vec![
            Point::new(0.0, 40.0),
            Point::new(0.0, 60.0),
            Point::new(0.0, 100.0),
        ];
        let rewrites = apply_jumps(&edges, &ARC);
        assert_eq!(rewritten(&rewrites, 1), None);
    }

    #[test]
    fn a_merged_edge_gives_its_own_corner_to_its_hop() {
        let turn = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)];
        let down = line("down", &[(82.0, -50.0), (82.0, 50.0)], "linear");
        // The port has no room for a hop 18 before a corner that reaches 14.142, and drops it.
        let plain = line("plain", &turn, "rounded");
        let rewrites = apply_jumps(&[plain, down.clone()], &ARC);
        assert_eq!(
            rewritten(&rewrites, 0),
            Some("M0,0 L85.858,0 Q100,0 100,14.142 L100,100")
        );
        let rewrites = apply_jumps(&[merged("lead", &turn, (false, false)), down], &ARC);
        assert_eq!(
            rewritten(&rewrites, 0),
            Some("M0,0 L76,0 A6,6 0 0 1 88,0 L92,0 Q100,0 100,8 L100,100")
        );
    }
}

/// The length that the straight runs of two edges share, over all pairs of `ids`.
fn drawn_twice(svg: &str, ids: &[&str]) -> f64 {
    let runs: Vec<Vec<Run>> = ids.iter().map(|id| runs(path_of(svg, id))).collect();
    let mut length = 0.0;
    for (at, edge) in runs.iter().enumerate() {
        for other in &runs[at + 1..] {
            length += edge
                .iter()
                .flat_map(|&a| other.iter().map(move |&b| overlap(a, b)))
                .sum::<f64>();
        }
    }
    length
}

/// Paints the nodes `a`, `b` and `c` in a column beside `s`, with routes that lead their edges
/// over one line into it, as a captured layout can have them.
fn paint_shared_routes(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    _: Option<Animation>,
) -> Result<String, RenderError> {
    let column = [("a", 0.0), ("b", 160.0), ("c", 320.0)];
    let place = |(id, x, y): (&str, f64, f64)| serde_json::json!({ "id": id, "x": x, "y": y, "width": 200.0, "height": 100.0 });
    let nodes: Vec<_> = [("s", 300.0, 160.0)]
        .into_iter()
        .chain(column.map(|(id, y)| (id, 0.0, y)))
        .map(place)
        .collect();
    let edges = column.map(|(id, y)| {
        let points = [
            (200.0, y + 50.0),
            (250.0, y + 50.0),
            (250.0, 210.0),
            (300.0, 210.0),
        ]
        .map(|(x, y)| serde_json::json!({ "x": x, "y": y }));
        serde_json::json!({ "id": format!("L_{id}_s_0"), "points": points })
    });
    pilot::paint_captured(input, serde_json::json!({ "nodes": nodes, "edges": edges }))
}

#[test]
fn a_captured_layout_draws_the_line_its_edges_share_once() {
    let text = "flowchart LR\n  s\n  a --> s\n  b --> s\n  c --> s\n";
    let ids = ["L_a_s_0", "L_b_s_0", "L_c_s_0"];
    let apart = serde_json::json!({ "elk": { "mergeEdges": false } });
    let apart = render_by(paint_shared_routes, apart, text, None);
    let joined = render_by(paint_shared_routes, serde_json::json!({}), text, None);
    assert!(drawn_twice(&apart, &ids) > 20.0);
    assert!(drawn_twice(&joined, &ids) < 0.1);
    assert_eq!(apart.matches("marker-end=").count(), 3);
    assert_eq!(joined.matches("marker-end=").count(), 1);
}

/// TALA leads alike edges over one line on its own; the drawing shows that line once.
#[cfg(feature = "tala")]
mod tala {
    use super::*;

    fn render_tala(config: serde_json::Value, text: &str) -> String {
        render_by(flowchart::render_with_tala, config, text, None)
    }

    /// Checks that the edges `ids`, which TALA leads into or out of one point, draw their shared
    /// line once, with `markers` arrowheads, and do not without the setting.
    fn check(text: &str, ids: &[&str], markers: usize) {
        let apart = render_tala(serde_json::json!({ "elk": { "mergeEdges": false } }), text);
        let joined = render_tala(serde_json::json!({}), text);
        assert!(drawn_twice(&apart, ids) > 20.0, "{text}");
        assert!(drawn_twice(&joined, ids) < 0.1, "{text}");
        assert_eq!(joined.matches("marker-end=").count(), markers, "{text}");
        // The layout is the same.
        let size = |svg: &str| svg[svg.find("viewBox").expect("a view box")..][..60].to_owned();
        assert_eq!(size(&apart), size(&joined));
    }

    #[test]
    fn alike_edges_draw_the_line_they_share_once() {
        check(
            "flowchart LR\n  a --> s\n  b --> s\n  c --> s\n  s --> d\n  s --> e\n  s --> f\n",
            &["L_a_s_0", "L_b_s_0", "L_c_s_0"],
            4,
        );
        check(
            "flowchart LR\n  a --> s\n  b --> s\n  c --> s\n  s --> d\n  s --> e\n  s --> f\n",
            &["L_s_d_0", "L_s_e_0", "L_s_f_0"],
            4,
        );
    }

    /// ELK keeps these apart, but TALA has already led them over one line.
    #[test]
    fn edges_with_labels_and_on_cycles_share_a_line_too() {
        check(
            "flowchart LR\n  a -->|yes| b\n  a -->|no| c\n  b --> e{Check}\n  c --> e\n  e --> g[Retry]\n  g --> a\n",
            &["L_a_b_0", "L_a_c_0"],
            5,
        );
    }

    #[test]
    fn edges_that_differ_keep_their_lines() {
        let text = "flowchart LR\n  a --> s\n  b -.-> s\n  c ==> s\n";
        let joined = render_tala(serde_json::json!({}), text);
        assert_eq!(joined.matches("marker-end=").count(), 3);
        for id in ["L_a_s_0", "L_b_s_0", "L_c_s_0"] {
            assert!(element_of(&joined, id).contains("marker-end="), "{id}");
        }
    }

    #[test]
    fn a_drawing_without_shared_lines_stays_as_it_is() {
        let text = "flowchart LR\n  a --> b\n  b --> c\n";
        let apart = serde_json::json!({ "elk": { "mergeEdges": false } });
        assert_eq!(
            render_tala(apart, text),
            render_tala(serde_json::json!({}), text)
        );
    }
}
