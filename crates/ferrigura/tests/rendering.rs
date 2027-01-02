//! Ferrigura's rendering (`docs/decisions/0023-the-default-rendering.md`): look and measures for
//! flowchart, state, class, ER, sequence, mindmap, pie, XY chart, quadrant chart, and gantt
//! diagrams.

use ferrigura::{ColorScheme, RenderOptions, Renderer, Value};

/// A flowchart with every role, a neutral node, a labeled edge and a subgraph.
const FLOW: &str = "flowchart TD\n  A([Request]) --> B{Authenticated?}\n  B -- yes --> C[Load profile]\n  B -- no --> D[Login page]\n  C --> E[(User DB)]\n  subgraph Billing\n    F[Create invoice] --> G[[Charge card]]\n  end\n  C --> F\n  G --> H((Done))\n  D -.-> A\n";

/// The options of a render with a fixed id.
fn default(scheme: Option<ColorScheme>) -> RenderOptions {
    RenderOptions {
        id: Some("d".to_owned()),
        color_scheme: scheme,
        ..RenderOptions::default()
    }
}

/// The values of every occurrence of an attribute, in document order.
fn attribute_values<'a>(svg: &'a str, name: &str) -> Vec<&'a str> {
    let pattern = format!(" {name}=\"");
    svg.match_indices(&pattern)
        .filter_map(|(at, _)| {
            let rest = &svg[at + pattern.len()..];
            rest.find('"').map(|end| &rest[..end])
        })
        .collect()
}

/// The horizontal place of the first group title of an SVG.
fn title_x(svg: &str) -> f64 {
    let marker = "<g class=\"cluster-label \" transform=\"translate(";
    let rest = &svg[svg.find(marker).expect("a group title") + marker.len()..];
    rest[..rest.find(',').expect("the x")]
        .parse()
        .expect("a number")
}

/// The left edge of the first group frame of an SVG.
fn frame_x(svg: &str) -> f64 {
    let group = &svg[svg.find("<g class=\"cluster ").expect("a group")..];
    let marker = " x=\"";
    let rest = &group[group.find(marker).expect("the frame's x") + marker.len()..];
    rest[..rest.find('"').expect("the x's end")]
        .parse()
        .expect("a number")
}

/// The part of an SVG that holds its nodes.
fn nodes(svg: &str) -> &str {
    &svg[svg.find("<g class=\"nodes\">").expect("the nodes")..]
}

/// The style sheet of an SVG.
fn style_sheet(svg: &str) -> &str {
    let start = svg.find("<style>").expect("a style sheet") + "<style>".len();
    let end = svg.find("</style>").expect("the style sheet's end");
    &svg[start..end]
}

/// A renderer that gives each edge its own port: what every edge that doesn't merge gets.
fn separate() -> Renderer {
    Renderer::new(&Value::from(
        serde_json::json!({ "elk": { "mergeEdges": false } }),
    ))
}

/// The size of the outline of the node with the given id: the `rect` of its group.
fn node_size(svg: &str, id: &str) -> (f64, f64) {
    let group = &svg[svg
        .find(&format!("id=\"d-flowchart-{id}-"))
        .expect("the node")..];
    let rect = &group[group
        .find("<rect class=\"basic label-container\"")
        .expect("its rect")..];
    let rect = &rect[..rect.find("/>").expect("the rect's end")];
    let number = |name: &str| -> f64 { attribute_values(rect, name)[0].parse().unwrap() };
    (number("width"), number("height"))
}

#[test]
fn a_node_gives_the_edges_of_its_busiest_side_room() {
    // Each edge keeps its own port here; merged edges share one.
    let renderer = separate();
    // Four edges meet `E` on one side, three leave `A`, one meets `F`.
    let across = "flowchart LR\n  A[Alpha] --> E[Echo]\n  B[Beta] --> E\n  C[Gamma] --> E\n  D[Delta] --> E\n  A --> F[Foxtrot]\n  A --> G[Golf]\n";
    let svg = renderer.render_with(across, &default(None)).unwrap();
    // 20 for each edge after the first, and 24 at both ends of the side.
    assert_eq!(node_size(&svg, "E"), (104.0, 108.0));
    assert_eq!(node_size(&svg, "A"), (104.0, 88.0));
    assert_eq!(node_size(&svg, "F"), (104.0, 46.0));

    // From top to bottom the side runs along the width, which a node usually has already. The
    // 108 the side needs rounds up to the next width class, 104 and a step of 24.
    let down = across.replace("flowchart LR", "flowchart TD");
    let svg = renderer.render_with(&down, &default(None)).unwrap();
    assert_eq!(node_size(&svg, "E"), (128.0, 46.0));
    let many = "flowchart TD\n  A --> Z[Sink]\n  B --> Z\n  C --> Z\n  D --> Z\n  E --> Z\n  F --> Z\n  G --> Z\n  H --> Z\n  I --> Z\n";
    let svg = renderer.render_with(many, &default(None)).unwrap();
    // 208 for nine edges, in the class of 224.
    assert_eq!(node_size(&svg, "Z"), (224.0, 46.0));

    // By default the alike edges of a side run together, and a group needs the room of one edge.
    let svg = Renderer::new(&Value::empty_object())
        .render_with(across, &default(None))
        .unwrap();
    assert_eq!(node_size(&svg, "E"), (104.0, 46.0));
    // `A → E` joins the larger group into `E`, so `A` has two ports: that edge and the line to
    // `F` and `G`.
    assert_eq!(node_size(&svg, "A"), (104.0, 68.0));
}

#[test]
fn the_edges_of_a_side_meet_the_node_around_its_middle() {
    // Each edge keeps its own port here; merged edges share one.
    let renderer = separate();
    // Three edges leave `A`, and four meet `E`.
    let across = "flowchart LR\n  A[Alpha] --> E[Echo]\n  B[Beta] --> E\n  C[Gamma] --> E\n  D[Delta] --> E\n  A --> F[Foxtrot]\n  A --> G[Golf]\n";
    let svg = renderer.render_with(across, &default(None)).unwrap();
    // Where the edges with the given ids start or end, along the layer, in order.
    let places = |svg: &str, ids: &[&str], end: bool, along_y: bool| -> Vec<f64> {
        let mut places: Vec<f64> = ids
            .iter()
            .map(|id| {
                let points = route(svg, id);
                let point = if end {
                    points[points.len() - 1]
                } else {
                    points[0]
                };
                if along_y { point.1 } else { point.0 }
            })
            .collect();
        places.sort_by(f64::total_cmp);
        places
    };
    // Neighbors are 20 apart.
    let assert_bundle = |places: &[f64]| {
        for pair in places.windows(2) {
            assert!((pair[1] - pair[0] - 20.0).abs() < 1e-6, "{places:?}");
        }
    };
    let out = places(&svg, &["L_A_E_0", "L_A_F_0", "L_A_G_0"], false, true);
    assert_bundle(&out);
    let into = places(
        &svg,
        &["L_A_E_0", "L_B_E_0", "L_C_E_0", "L_D_E_0"],
        true,
        true,
    );
    assert_bundle(&into);
    // `A` is 88 high for its three edges: the outer ones are 24 from its corners, not on them.
    assert_eq!(node_size(&svg, "A").1, 88.0);
    assert!((out[2] - out[0] - (88.0 - 2.0 * 24.0)).abs() < 1e-6);

    // From top to bottom the side runs along the width, and a node is wider than its edges need:
    // they still sit 20 apart, around the middle.
    let down = across.replace("flowchart LR", "flowchart TD");
    let svg = renderer.render_with(&down, &default(None)).unwrap();
    let out = places(&svg, &["L_A_E_0", "L_A_F_0", "L_A_G_0"], false, false);
    assert_bundle(&out);
    let (width, _) = node_size(&svg, "A");
    assert!(width > 88.0);
}

/// The points of the route of the edge with the given id.
fn route(svg: &str, id: &str) -> Vec<(f64, f64)> {
    let edge = &svg[svg.find(&format!("data-id=\"{id}\"")).expect("the edge")..];
    let points = attribute_values(edge, "data-points")[0];
    let json = String::from_utf8(base64_decode(points)).expect("the points are text");
    let json: serde_json::Value = serde_json::from_str(&json).expect("the points are JSON");
    json.as_array()
        .expect("a list of points")
        .iter()
        .map(|point| (point["x"].as_f64().unwrap(), point["y"].as_f64().unwrap()))
        .collect()
}

/// Decodes standard base64 with padding.
fn base64_decode(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut bits, mut count) = (0_u32, 0);
    for byte in text.bytes().filter(|byte| *byte != b'=') {
        let value = ALPHABET.iter().position(|c| *c == byte).expect("base64") as u32;
        bits = (bits << 6) | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    out
}

#[test]
fn the_mode_places_nodes_so_that_edges_run_straight() {
    // Two sources, two middle nodes and a sink: Brandes & Koepf leaves steps that a placement by
    // network simplex does not.
    let text = "flowchart LR\n  A[Alpha] --> D[Delta]\n  B[Beta] --> C[Gamma]\n  A --> C\n  B --> D\n  A -- sync --> E[Echo]\n  B == bulk ==> E\n  C <--> E\n  D --o E\n  D --x F[Foxtrot]\n";
    let straight = |svg: &str, id: &str| {
        let points = route(svg, id);
        points
            .iter()
            .all(|point| (point.1 - points[0].1).abs() < 1e-6)
    };
    let svg = separate().render_with(text, &default(None)).unwrap();
    let edges = ["L_A_C_0", "L_B_D_0", "L_C_E_0"];
    for edge in edges {
        assert!(straight(&svg, edge), "{edge} bends");
    }
    // A placement strategy the configuration names is the user's: the default keeps it.
    let config = Value::from(serde_json::json!({
        "elk": { "nodePlacementStrategy": "BRANDES_KOEPF", "mergeEdges": false }
    }));
    let kept = Renderer::new(&config)
        .render_with(text, &default(None))
        .unwrap();
    assert!(edges.iter().any(|edge| !straight(&kept, edge)));
}

/// The middle of the node with the given id.
fn node_middle(svg: &str, id: &str) -> (f64, f64) {
    let group = &svg[svg
        .find(&format!("id=\"d-flowchart-{id}-"))
        .expect("the node")..];
    let marker = "transform=\"translate(";
    let rest = &group[group.find(marker).expect("its place") + marker.len()..];
    let (x, y) = rest[..rest.find(')').expect("the place's end")]
        .split_once(", ")
        .expect("two numbers");
    (x.parse().unwrap(), y.parse().unwrap())
}

/// Whether the route of the edge with the given id has one place across the flow, for a flow
/// from top to bottom.
fn runs_straight_down(svg: &str, id: &str) -> bool {
    let points = route(svg, id);
    points
        .iter()
        .all(|point| (point.0 - points[0].0).abs() < 1e-6)
}

#[test]
fn the_main_flow_stands_on_one_axis_and_a_fan_around_it() {
    let renderer = Renderer::new(&Value::empty_object());
    // A decision with two branches that meet again.
    let text = "flowchart TD\n  S([Start]) --> V{Valid?}\n  V -- yes --> P[Process]\n  V -- no --> R[Reject]\n  P --> M[Merge results]\n  R --> M\n  M --> N[Notify]\n  N --> E([End])\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    for edge in ["L_S_V_0", "L_M_N_0", "L_N_E_0"] {
        assert!(runs_straight_down(&svg, edge), "{edge} bends");
    }
    // The decision and the node the branches meet in stand in the middle of the two branches,
    // and on one line with the start and the end.
    let x = |id: &str| node_middle(&svg, id).0;
    let between = (x("P") + x("R")) / 2.0;
    for node in ["S", "V", "M", "N", "E"] {
        assert!((x(node) - between).abs() <= 1.0, "{node} at {}", x(node));
    }
    // ELK's network simplex placement, which a configuration can name, puts the decision over
    // one branch.
    let config = Value::from(serde_json::json!({
        "elk": { "nodePlacementStrategy": "NETWORK_SIMPLEX" }
    }));
    let placed = Renderer::new(&config)
        .render_with(text, &default(None))
        .unwrap();
    let off = (node_middle(&placed, "V").0
        - (node_middle(&placed, "P").0 + node_middle(&placed, "R").0) / 2.0)
        .abs();
    assert!(off > 1.0, "{off}");
}

#[test]
fn a_chain_stays_straight_beside_an_edge_that_skips_it() {
    let renderer = Renderer::new(&Value::empty_object());
    // `A --> D` skips two nodes, and `B --> A` runs against the flow.
    let text = "flowchart TD\n  A[Checkout] --> B[Payment]\n  B --> C[Fulfil]\n  C --> D[Ship]\n  A --> D\n  B -- declined --> A\n  D --> E([Done])\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    for edge in ["L_A_B_0", "L_B_C_0", "L_C_D_0", "L_D_E_0"] {
        assert!(runs_straight_down(&svg, edge), "{edge} bends");
    }
    assert!(!runs_straight_down(&svg, "L_A_D_0"));
    let x = |id: &str| node_middle(&svg, id).0;
    for node in ["B", "C", "D", "E"] {
        assert!((x(node) - x("A")).abs() <= 1.0, "{node} at {}", x(node));
    }
}

#[test]
fn an_even_bundle_moves_so_that_its_straight_edge_leaves_from_the_middle() {
    let renderer = Renderer::new(&Value::empty_object());
    // `B` has two edges out: one to `E` below it, and one that runs past `E` to `D`.
    let text = "flowchart TD\n  A --> B\n  A --> C\n  B --> E\n  B --> D\n  C --> D\n  C --> F\n  E --> D\n  F --> D\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let x = |id: &str| node_middle(&svg, id).0;
    for (edge, from, to) in [("L_B_E_0", "B", "E"), ("L_C_F_0", "C", "F")] {
        assert!(runs_straight_down(&svg, edge), "{edge} bends");
        assert!((x(from) - x(to)).abs() <= 1.0);
        // The edge leaves from the middle of its node, and the other edge 20 beside it.
        assert!((route(&svg, edge)[0].0 - x(from)).abs() <= 1.0);
    }
    assert!(((route(&svg, "L_B_D_0")[0].0 - x("B")).abs() - 20.0).abs() <= 1.0);
    // The whole is symmetric: `A` and `D` stand between `B` and `C`.
    let between = (x("B") + x("C")) / 2.0;
    assert!((x("A") - between).abs() <= 1.0);
    assert!((x("D") - between).abs() <= 1.0);
}

#[test]
fn a_node_stands_in_the_middle_of_an_even_fan_of_equals() {
    // Each edge keeps its own port here; merged edges share one.
    let renderer = separate();
    // `B` has a child of its own and `A` none: the two are still equals under `P`.
    let text = "flowchart TD\n  P --> A\n  P --> B\n  B --> C\n  Q --> R\n  R --> S\n  R --> T\n  S --> U\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let x = |id: &str| node_middle(&svg, id).0;
    assert!((x("P") - (x("A") + x("B")) / 2.0).abs() <= 1.0);
    // A chain with a branch beside it is no fan: the chain runs straight on.
    for edge in ["L_Q_R_0", "L_R_S_0", "L_S_U_0"] {
        assert!(runs_straight_down(&svg, edge), "{edge} bends");
    }
    assert!(!runs_straight_down(&svg, "L_R_T_0"));
    // A class diagram: each parent stands in the middle of its two children.
    let text = "classDiagram\n  class Shape { <<interface>> +area() double }\n  class Polygon { <<abstract>> #List~Point~ vertices }\n  class Triangle { +area() double }\n  class Rectangle { -double width +area() double }\n  class Circle { -double radius }\n  Shape <|.. Circle\n  Shape <|.. Polygon\n  Polygon <|-- Triangle\n  Polygon <|-- Rectangle\n  Rectangle <|-- Square\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let x = |name: &str| class_middle(&svg, name).0;
    assert!((x("Polygon") - (x("Triangle") + x("Rectangle")) / 2.0).abs() <= 1.0);
    assert!((x("Shape") - (x("Circle") + x("Polygon")) / 2.0).abs() <= 1.0);
    assert!((x("Square") - x("Rectangle")).abs() <= 1.0);
}

#[test]
fn a_group_leaves_equal_room_around_its_content() {
    let source = "flowchart TD\n subgraph Billing\n F[Invoice]\n end\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(source, &default(None))
        .unwrap();
    let (x, y) = node_middle(&svg, "F");
    let (w, h) = node_size(&svg, "F");
    let group = &svg[svg.find("<g class=\"cluster ").expect("a group")..];
    let number = |name: &str| attribute_values(group, name)[0].parse::<f64>().unwrap();
    assert_eq!((number("width"), number("height")), (w + 48.0, h + 48.0));
    assert_eq!(
        (number("x"), number("y")),
        (x - w / 2.0 - 24.0, y - h / 2.0 - 24.0)
    );
}

/// How far each rounded corner of the drawn edges of an SVG starts before its bend: the distance
/// from the end of the straight part to the control point of the quadratic, in document order.
fn corner_cuts(svg: &str) -> Vec<f64> {
    let mut cuts = Vec::new();
    for (at, _) in svg.match_indices("<path d=\"M") {
        let rest = &svg[at + "<path d=\"".len()..];
        let tag = &rest[..rest.find('>').expect("the tag's end")];
        if !tag.contains("data-edge=\"true\"") {
            continue;
        }
        let d = &rest[..rest.find('"').expect("the path's end")];
        let mut last = (0.0, 0.0);
        let mut commands = d
            .char_indices()
            .filter(|(_, c)| c.is_ascii_alphabetic())
            .peekable();
        while let Some((start, command)) = commands.next() {
            let end = commands.peek().map_or(d.len(), |(next, _)| *next);
            let values: Vec<f64> = d[start + 1..end]
                .split([',', ' '])
                .filter(|part| !part.is_empty())
                .map(|part| part.parse().expect("a number"))
                .collect();
            match command {
                'M' | 'L' => last = (values[0], values[1]),
                'Q' => {
                    cuts.push((values[0] - last.0).hypot(values[1] - last.1));
                    last = (values[2], values[3]);
                }
                _ => {}
            }
        }
    }
    cuts
}

#[test]
fn every_corner_with_room_for_it_turns_on_the_full_radius() {
    let renderer = Renderer::new(&Value::empty_object());
    // A right angle on the radius 10 starts 10 √2 before its bend and takes at most half of each
    // part. The layers stand 30 from the turns of the edges between them, and a part next to a
    // node counts from the node, before its arrowhead, so every corner of a fan has its radius,
    // at the root and in a group, from top to bottom and from left to right.
    let full = 10.0 * std::f64::consts::SQRT_2;
    for text in [
        "flowchart TD\n  A[Order] --> B[Pack] & C[Ship] & D[Bill]\n",
        "flowchart LR\n  A[Order] --> B[Pack] & C[Ship] & D[Bill]\n  B --> E[Done]\n  C --> E\n",
        "flowchart TD\n  subgraph Work\n    A[Order] --> B[Pack] & C[Ship]\n  end\n",
        "stateDiagram-v2\n  Idle --> Running\n  Idle --> Paused\n  Idle --> Stopped\n",
    ] {
        let svg = renderer.render_with(text, &default(None)).unwrap();
        let cuts = corner_cuts(&svg);
        assert!(!cuts.is_empty(), "{text}");
        for cut in cuts {
            assert!((cut - full).abs() < 1e-6, "{text}: a corner of {cut}");
        }
    }
}

#[test]
fn the_arrowheads_are_the_modes_own() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(FLOW, &default(None)).unwrap();
    let head = "id=\"d_flowchart-v2-pointEnd-margin\" class=\"marker flowchart-v2\" viewBox=";
    assert!(svg.contains(&format!("{head}\"0 0 10 9\" refX=\"10\" refY=\"4.5\"")));
    assert!(svg.contains("<path d=\"M 0 0 L 10 4.5 L 0 9 L 2.25 4.5 z\""));
    assert!(svg.contains("id=\"d_flowchart-v2-circleEnd-margin\""));
    // A colored edge takes a colored copy of the default's arrowhead.
    let coloured = format!("{FLOW}  linkStyle 0 stroke:#d33\n");
    let svg = renderer.render_with(&coloured, &default(None)).unwrap();
    let at = svg
        .find("id=\"d_flowchart-v2-pointEnd-margin__d33\"")
        .expect("the colored marker");
    assert!(svg[at..].starts_with(
        "id=\"d_flowchart-v2-pointEnd-margin__d33\" class=\"marker flowchart-v2\" viewBox=\"0 0 10 9\""
    ));
    // A thick edge stays slimmer than its arrowhead.
    assert!(style_sheet(&svg).contains("#d .edge-thickness-thick{stroke-width:3px;}"));
}

#[test]
fn an_edge_label_interrupts_its_edge() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(FLOW, &default(None)).unwrap();
    let background = |svg: &str| {
        let labels = &svg[svg.find("<g class=\"edgeLabels\">").expect("the labels")..];
        let labels = &labels[..labels.find("<g class=\"nodes\">").expect("the nodes")];
        let number = |name: &str| -> f64 { attribute_values(labels, name)[0].parse().unwrap() };
        (
            number("x"),
            number("width"),
            number("height"),
            attribute_values(labels, "rx")
                .first()
                .copied()
                .map(str::to_owned),
        )
    };
    let (_gap_x, gap_width, gap_height, gap_radius) = background(&svg);
    assert_eq!(gap_radius.as_deref(), Some("6"));
    assert!(gap_width > 0.0 && gap_height > 0.0);
    // The box is not painted: the edges are masked there, with one hole for each of the two labels.
    assert!(style_sheet(&svg).contains("#d .edgeLabel rect.background{fill:none;stroke:none;}"));
    let mask = &svg[svg.find("<mask id=\"d-label-gaps\"").expect("the mask")..];
    let mask = &mask[..mask.find("</mask>").expect("the mask's end")];
    assert_eq!(mask.matches("fill=\"black\"").count(), 2);
    assert_eq!(mask.matches("fill=\"white\"").count(), 1);
    assert!(svg.contains("</mask><g mask=\"url(#d-label-gaps)\"><path "));
    // A diagram without edge labels has no mask.
    let bare = renderer
        .render_with("flowchart TD\n  A --> B\n", &default(None))
        .unwrap();
    assert!(!bare.contains("<mask"));
}

#[test]
fn the_gap_of_a_label_interrupts_no_edge_beside_it() {
    let renderer = Renderer::new(&Value::empty_object());
    // Edges between the same two nodes run 20 apart by default. A label of one line fits between
    // them, and the layout moves an edge aside for a higher one.
    let one_line = "flowchart LR\n  A[Draft] --> B{Review}\n  B -->|approved| C[Published]\n  B -->|changes| A\n";
    let three_lines = "flowchart LR\n  A[Draft] --> B{Review}\n  B -->|approved| C[Published]\n  B -->|changes<br/>requested<br/>again| A\n  A -->|second<br/>look| B\n";
    let down = "flowchart TD\n  A[Author] -- submits draft --> R[Reviewer]\n  R -- requests changes --> A\n  R -- approves --> P[Publish]\n";
    for text in [one_line, three_lines, down] {
        let svg = renderer.render_with(text, &default(None)).unwrap();
        let mask = &svg[svg.find("<mask id=\"d-label-gaps\"").expect("the mask")..];
        let mask = &mask[..mask.find("</mask>").expect("the mask's end")];
        let number = |rect: &str, name: &str| -> f64 {
            attribute_values(rect, name)[0].parse().expect("a number")
        };
        let gaps: Vec<(f64, f64, f64, f64)> = mask
            .split("<rect")
            .filter(|rect| rect.contains("fill=\"black\""))
            .map(|rect| {
                (
                    number(rect, "x"),
                    number(rect, "y"),
                    number(rect, "width"),
                    number(rect, "height"),
                )
            })
            .collect();
        let edges: Vec<&str> = svg
            .match_indices(" data-id=\"L_")
            .map(|(at, _)| {
                let rest = &svg[at + " data-id=\"".len()..];
                &rest[..rest.find('"').expect("the id's end")]
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        assert!(!gaps.is_empty() && edges.len() >= 3, "{text}");
        for &(x, y, width, height) in &gaps {
            // The routes are orthogonal, so a part of a route crosses the box when their extents
            // overlap.
            let crossing = edges
                .iter()
                .filter(|edge| {
                    route(&svg, edge).windows(2).any(|part| {
                        let (left, right) = (part[0].0.min(part[1].0), part[0].0.max(part[1].0));
                        let (top, bottom) = (part[0].1.min(part[1].1), part[0].1.max(part[1].1));
                        right > x && left < x + width && bottom > y && top < y + height
                    })
                })
                .count();
            assert_eq!(crossing, 1, "the gap at {x}, {y} in {text}");
        }
    }
}

#[test]
fn a_group_title_sits_at_the_left_and_clear_of_the_edges() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(FLOW, &default(None)).unwrap();
    // The title of `Billing` sits on the top border, aligned with the content inset.
    assert_eq!(title_x(&svg), frame_x(&svg) + 24.0);
    let frame_y: f64 = {
        let group = &svg[svg.find("<g class=\"cluster ").expect("a group")..];
        attribute_values(group, "y")[0].parse().unwrap()
    };
    let marker = "<g class=\"cluster-label \" transform=\"translate(";
    let title = &svg[svg.find(marker).expect("a title") + marker.len()..];
    let title_y: f64 = title
        [title.find(", ").expect("the y") + 2..title.find(')').expect("the end")]
        .parse()
        .unwrap();
    assert!((title_y - (frame_y - 12.0)).abs() < 1e-6);

    // An edge that enters where the title would sit moves the title past it.
    let crossed = "flowchart TD\n  A[Start] --> B[One]\n  A --> C[Two]\n  subgraph G [New title]\n    B\n    C\n  end\n";
    let svg = renderer.render_with(crossed, &default(None)).unwrap();
    assert!(title_x(&svg) > frame_x(&svg) + 24.0);
    // A short title has room before that edge and stays at the left.
    let short = crossed.replace("New title", "Tag");
    let svg = renderer.render_with(&short, &default(None)).unwrap();
    assert_eq!(title_x(&svg), frame_x(&svg) + 24.0);
}

#[test]
fn render_and_render_with_default_produce_identical_role_output() {
    let renderer = Renderer::new(&Value::empty_object());
    let drawn = renderer.render(FLOW).unwrap();
    assert_eq!(
        renderer
            .render_with(FLOW, &RenderOptions::default())
            .unwrap(),
        drawn
    );
    assert!(drawn.contains("data-role"));
}

/// The width and the height of the outline of the decision with the given id: its `polygon`.
fn decision_size(svg: &str, id: &str) -> (f64, f64) {
    let group = &svg[svg
        .find(&format!("id=\"d-flowchart-{id}-"))
        .expect("the node")..];
    let points = attribute_values(group, "points")[0];
    let corners: Vec<(f64, f64)> = points
        .split(' ')
        .map(|pair| {
            let (x, y) = pair.split_once(',').expect("a pair");
            (x.parse().unwrap(), y.parse().unwrap())
        })
        .collect();
    let extent = |pick: fn(&(f64, f64)) -> f64| {
        let values: Vec<f64> = corners.iter().map(pick).collect();
        values.iter().copied().fold(f64::MIN, f64::max)
            - values.iter().copied().fold(f64::MAX, f64::min)
    };
    (extent(|p| p.0), extent(|p| p.1))
}

/// The middle of the label of the edge with the given id.
fn label_middle(svg: &str, id: &str) -> (f64, f64) {
    let at = svg
        .find(&format!("<g class=\"label\" data-id=\"{id}\""))
        .expect("the label");
    let marker = "<g class=\"edgeLabel\" transform=\"translate(";
    let start = svg[..at].rfind(marker).expect("its place") + marker.len();
    let (x, y) = svg[start..start + svg[start..].find(')').expect("the place's end")]
        .split_once(", ")
        .expect("two numbers");
    (x.parse().unwrap(), y.parse().unwrap())
}

#[test]
fn a_decision_is_a_flat_diamond() {
    let renderer = Renderer::new(&Value::empty_object());
    let text = "flowchart TD\n  A{Valid?} --> B[Process]\n  B --> C{\"Is the customer allowed<br/>to order on credit?\"}\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let (_, box_height) = node_size(&svg, "B");
    for id in ["A", "C"] {
        let (width, height) = decision_size(&svg, id);
        // Wider than tall; a label of one line makes it more than twice as wide.
        assert!(width > height, "{id}: {width} by {height}");
        assert!(id != "A" || width > 2.0 * height, "{width} by {height}");
        assert!(height > box_height, "{id}: {height}");
    }
    // The edge into it and out of it meet its tips.
    let (x, y) = node_middle(&svg, "A");
    let (_, height) = decision_size(&svg, "A");
    let out = route(&svg, "L_A_B_0");
    assert!((out[0].0 - x).abs() < 1e-6 && (out[0].1 - (y + height / 2.0)).abs() < 1e-3);
    let (x, y) = node_middle(&svg, "C");
    let (_, height) = decision_size(&svg, "C");
    let into = route(&svg, "L_B_C_0");
    let end = into[into.len() - 1];
    // The layout puts the port on a whole unit, which a decision of a fractional width is not.
    assert!((end.0 - x).abs() < 0.5 && (end.1 - (y - height / 2.0)).abs() < 0.5);
}

/// A decision with three labeled branches, the middle one on its axis.
const THREE: &str = "flowchart TD\n  A[Order] --> B{Size?}\n  B -->|small| C[Envelope]\n  B -->|medium| D[Box]\n  B -->|large| E[Crate]\n  C --> F[Ship]\n  D --> F\n  E --> F\n";

#[test]
fn a_retry_leaves_the_side_tip_and_the_through_path_stays_straight() {
    let renderer = Renderer::new(&Value::empty_object());
    for direction in ["LR", "RL", "TD", "BT"] {
        let horizontal = matches!(direction, "LR" | "RL");
        let project = |(x, y)| if horizontal { (x, y) } else { (y, x) };
        let sign = if matches!(direction, "RL" | "BT") {
            -1.0
        } else {
            1.0
        };
        for branches in [
            "C -->|Yes| D --> E\n C -->|No| F --> B",
            "C -->|Back| F --> B\n C -->|Next| D --> E",
        ] {
            let text = format!("flowchart {direction}\n A --> B --> C{{Approved?}}\n {branches}");
            let svg = renderer.render_with(&text, &default(None)).unwrap();
            let (along, across) = project(node_middle(&svg, "C"));
            let (width, height) = project(decision_size(&svg, "C"));
            let forward = route(&svg, "L_C_D_0");
            let retry = route(&svg, "L_C_F_0");
            let (x, y) = project(forward[0]);
            assert!((x - along - sign * width / 2.).abs() < 0.01 && (y - across).abs() < 0.01);
            let (x, y) = project(retry[0]);
            assert!((x - along).abs() < 0.01 && (y - across - height / 2.).abs() < 0.01);
            assert!(
                forward
                    .into_iter()
                    .all(|p| (project(p).1 - across).abs() < 1.)
            );
            assert!(retry.into_iter().all(|p| (project(p).0 - along).abs() < 1.));
            assert_eq!(route(&svg, "L_F_B_0").len(), 3);
            assert!((project(label_middle(&svg, "L_C_F_0")).0 - along).abs() < 1.);
        }
    }
}

#[test]
fn two_nearby_branches_leave_from_opposite_tips() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer
        .render_with(
            "flowchart LR\n A --> B{Approved?}\n B -->|Yes| C\n B -->|No| D",
            &default(None),
        )
        .unwrap();
    let (x, y) = node_middle(&svg, "B");
    let (_, height) = decision_size(&svg, "B");
    let a = route(&svg, "L_B_C_0")[0];
    let b = route(&svg, "L_B_D_0")[0];
    assert!((a.0 - x).abs() < 0.01 && (b.0 - x).abs() < 0.01);
    assert!((a.1 - b.1).abs() >= height - 0.01 && (a.1 + b.1 - 2. * y).abs() < 0.01);
}

#[test]
fn a_branch_beside_a_decision_leaves_from_its_side_tip() {
    let renderer = Renderer::new(&Value::empty_object());
    for direction in ["TD", "BT", "LR", "RL"] {
        let text = THREE.replace("TD", direction);
        let svg = renderer.render_with(&text, &default(None)).unwrap();
        let across_y = matches!(direction, "LR" | "RL");
        // Across the flow, and along it.
        let split = |p: (f64, f64)| if across_y { (p.1, p.0) } else { p };
        let middle = split(node_middle(&svg, "B"));
        let (width, height) = decision_size(&svg, "B");
        let half = if across_y { height } else { width } / 2.0;
        for (edge, target, side) in [("L_B_C_0", "C", -1.0), ("L_B_E_0", "E", 1.0)] {
            let points: Vec<(f64, f64)> = route(&svg, edge).into_iter().map(split).collect();
            // Out of the tip, across, one turn, and into the target along the flow.
            assert_eq!(points.len(), 3, "{direction} {edge}: {points:?}");
            assert!((points[0].0 - (middle.0 + side * half)).abs() < 1e-3);
            assert!((points[0].1 - middle.1).abs() < 1e-3);
            assert!((points[1].1 - middle.1).abs() < 1e-3);
            assert!((points[1].0 - points[2].0).abs() < 1e-6);
            let goal = split(node_middle(&svg, target));
            assert!((points[2].0 - goal.0).abs() <= 1.0, "{direction} {edge}");
            // The label sits on the last part, where the edge has a gap for it.
            let label = split(label_middle(&svg, edge));
            assert!((label.0 - points[2].0).abs() <= 2.0, "{direction} {edge}");
            let (low, high) = (points[1].1.min(points[2].1), points[1].1.max(points[2].1));
            assert!(low < label.1 && label.1 < high, "{direction} {edge}");
        }
        // The branch on the axis goes straight on from the tip facing the flow.
        let straight: Vec<(f64, f64)> = route(&svg, "L_B_D_0").into_iter().map(split).collect();
        assert!(straight.iter().all(|p| (p.0 - middle.0).abs() < 1e-6));
        assert!(svg.contains("-label-gaps\""));
    }
}

#[test]
fn a_decisions_self_loop_takes_a_side_no_branch_needs() {
    let renderer = Renderer::new(&Value::empty_object());
    // Branches to both sides: both leave from the tips and turn once, and the loop stands below
    // the decision, on the side that faces the flow.
    let text = "flowchart TD\n  S --> D{Valid?}\n  D -->|again| D\n  D -->|yes| A\n  D -->|no| B\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let (x, y) = node_middle(&svg, "D");
    let (width, height) = decision_size(&svg, "D");
    for (edge, side) in [("L_D_A_0", -1.0), ("L_D_B_0", 1.0)] {
        let points = route(&svg, edge);
        assert_eq!(points.len(), 3, "{edge}: {points:?}");
        assert!(
            (points[0].0 - (x + side * width / 2.0)).abs() < 1e-3,
            "{edge}"
        );
        assert!((points[0].1 - y).abs() < 1e-3, "{edge}");
    }
    let looped = route(&svg, "L_D_D_0");
    assert!(
        looped.iter().all(|p| (p.0 - x).abs() <= 10.0 + 1e-6),
        "{looped:?}"
    );
    assert!(
        looped.iter().all(|p| p.1 > y) && looped.iter().any(|p| p.1 > y + height / 2.0 + 16.0),
        "{looped:?}"
    );
    // A branch to one side: the loop takes the other tip, and the branch leaves from its own.
    let chain =
        "flowchart TD\n  S --> D{Valid?}\n  D -->|again| D\n  D -->|yes| A --> E\n  D -->|no| B\n";
    let svg = renderer.render_with(chain, &default(None)).unwrap();
    let (x, y) = node_middle(&svg, "D");
    let width = decision_size(&svg, "D").0;
    let branch = route(&svg, "L_D_B_0");
    assert_eq!(branch.len(), 3, "{branch:?}");
    assert!((branch[0].0 - (x + width / 2.0)).abs() < 1e-3 && (branch[0].1 - y).abs() < 1e-3);
    // The loop leaves the left tip, 32 out.
    let looped = route(&svg, "L_D_D_0");
    let left = looped.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    assert!(looped.iter().all(|p| p.0 < x), "{looped:?}");
    assert!((left - (x - width / 2.0 - 32.0)).abs() < 1e-3, "{looped:?}");
}

#[test]
fn a_branch_that_passes_a_layer_keeps_its_route() {
    let renderer = Renderer::new(&Value::empty_object());
    // `Express` stands a layer below `Queue`: its branch passes the layer of `Queue`.
    let text = "flowchart TD\n  A{Route?} -->|fast| B[Express]\n  A -->|slow| C[Queue]\n  C --> D[Batch]\n  D --> E[Deliver]\n  A --> E\n  B --> E\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let points = route(&svg, "L_A_B_0");
    assert!(points.len() > 3, "{points:?}");
    let (x, y) = node_middle(&svg, "A");
    assert!(points[0].1 > y && (points[0].0 - x).abs() < decision_size(&svg, "A").0 / 4.0);
}

#[test]
fn a_shape_with_a_meaning_carries_its_role() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(FLOW, &default(None)).unwrap();
    assert_eq!(
        attribute_values(&svg, "data-role"),
        ["terminal", "decision", "data", "terminal"]
    );
    let sheet = style_sheet(&svg);
    for rule in [
        "#d [data-role=\"terminal\"].node rect,",
        "fill:var(--terminalBkg);stroke:var(--terminalBorder);",
        "#d [data-role=\"decision\"].node .label text{fill:var(--decisionText);",
        "fill:var(--dataBkg);stroke:var(--dataBorder);",
    ] {
        assert!(sheet.contains(rule), "{rule}");
    }
}

#[test]
fn the_flowchart_distinguishes_start_stadiums_from_other_terminals() {
    let source = "flowchart LR
  A([Draft]) --> B[Review] --> C{Approved?}
  C --> D([Live])
  X([Outside]) <--> Y([Paired])
  X ~~~ A
";
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer
        .render_with(source, &default(Some(ColorScheme::Auto)))
        .unwrap();
    let node_tag = |id| {
        let start = svg
            .find(&format!("id=\"d-flowchart-{id}-"))
            .expect("a node");
        let tag = &svg[start..];
        &tag[..tag.find('>').expect("the end of the node tag")]
    };
    assert!(node_tag("A").contains("data-flow-style=\"start\""));
    assert!(node_tag("B").contains("data-flow-style=\"process\""));
    for id in ["D", "X", "Y"] {
        assert!(node_tag(id).contains("data-role=\"terminal\""));
        assert!(!node_tag(id).contains("data-flow-style"));
    }

    let sheet = style_sheet(&svg);
    for declaration in [
        "--flowStartBkg:light-dark(#DFEFFF,#213449);",
        "--flowStartText:light-dark(#095EA8,#8BCBFF);",
        "--mainBkg:light-dark(#F6F7F9,#242831);",
        "--flowDecisionBkg:light-dark(#FFF1D2,var(--decisionBkg));",
    ] {
        assert!(sheet.contains(declaration), "{declaration}");
    }
}

#[test]
fn outlines_are_hairlines_and_corners_are_round() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(FLOW, &default(None)).unwrap();
    let sheet = style_sheet(&svg);
    assert!(sheet.contains("#d .edge-thickness-normal{stroke-width:1.5px;}"));
    assert!(sheet.contains("stroke:var(--nodeBorder);stroke-width:1.25px;"));
    assert!(!sheet.contains("stroke-width:2px"));
    // Three rectangle nodes and the frame of the subgraph.
    assert_eq!(attribute_values(nodes(&svg), "rx"), ["13", "13", "13"]);
    assert!(svg.contains("<rect rx=\"12\" ry=\"12\""));
    assert!(svg.contains("<feDropShadow dx=\"0\" dy=\"1\" stdDeviation=\"1.5\""));
}

#[test]
fn a_group_uses_its_own_tint_without_taking_a_palette_slot() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(FLOW, &default(None)).unwrap();
    assert!(!svg.contains("data-color-id"));
    assert!(!style_sheet(&svg).contains("--borderColor0"));
    assert!(svg.contains("fill=\"#F3F4F6\" stroke=\"#8891A2\""));
    assert!(
        style_sheet(&svg).contains(
            "#d [data-look=\"neo\"].cluster rect{stroke:var(--clusterBorder);filter:none;}"
        )
    );
}

#[test]
fn the_color_scheme_chooses_the_tone() {
    let renderer = Renderer::new(&Value::empty_object());
    let light = renderer
        .render_with(FLOW, &default(Some(ColorScheme::Light)))
        .unwrap();
    let dark = renderer
        .render_with(FLOW, &default(Some(ColorScheme::Dark)))
        .unwrap();
    let auto = renderer
        .render_with(FLOW, &default(Some(ColorScheme::Auto)))
        .unwrap();
    assert!(style_sheet(&light).contains("--mainBkg:#F6F7F9;"));
    assert!(style_sheet(&light).contains("--terminalBkg:#0969C3;"));
    assert!(style_sheet(&dark).contains("--mainBkg:#242831;"));
    assert!(style_sheet(&dark).contains("--terminalBkg:#1072CD;"));
    assert!(style_sheet(&auto).contains("--mainBkg:light-dark(#F6F7F9,#242831);"));
    assert!(style_sheet(&auto).contains("--terminalBkg:light-dark(#0969C3,#1072CD);"));
    // Without a color scheme the render is light.
    assert_eq!(
        style_sheet(&renderer.render_with(FLOW, &default(None)).unwrap()),
        style_sheet(&light)
    );
}

#[test]
fn an_accent_colors_the_roles_that_share_it() {
    let renderer = Renderer::new(&Value::empty_object());
    for (diagram, declarations) in [
        (
            FLOW,
            &[
                "--terminalBkg:#267D73;",
                "--terminalBorder:#267D73;",
                "--terminalText:#FFFFFF;",
                "--decisionBorder:#B7791F;",
                "--dataBorder:#2E957B;",
            ][..],
        ),
        (
            STATES,
            &[
                "--terminalBkg:#267D73;",
                "--terminalBorder:#267D73;",
                "path[fill=\"none\"]{fill:none;stroke:var(--terminalBorder);}",
                "g path{fill:var(--terminalBkg);stroke:var(--terminalBkg);}",
            ],
        ),
        (
            CLASSES,
            &[
                "--interfaceBkg:#EEF5F4;",
                "--interfaceBorder:#267D73;",
                "--enumerationBorder:#3F8F79;",
            ],
        ),
        (
            "sequenceDiagram\n  actor Client\n  participant API\n  Client->>API: Send\n",
            &["--terminalBorder:#267D73;", "stroke:var(--terminalBorder);"],
        ),
    ] {
        let text =
            format!("---\nconfig:\n  themeVariables:\n    accentColor: '#267D73'\n---\n{diagram}");
        let svg = renderer.render_with(&text, &default(None)).unwrap();
        for declaration in declarations {
            assert!(style_sheet(&svg).contains(declaration), "{declaration}");
        }
    }
}

#[test]
fn an_accent_uses_the_built_in_color_for_a_tone_where_it_fails() {
    let config = Value::from(serde_json::json!({ "themeVariables": { "accentColor": "#ddd" } }));
    let renderer = Renderer::new(&config);
    let svg = renderer
        .render_with(FLOW, &default(Some(ColorScheme::Auto)))
        .unwrap();
    assert!(style_sheet(&svg).contains("--terminalBkg:light-dark(#0969C3,#ddd);"));
    assert!(style_sheet(&svg).contains("--terminalText:light-dark(#FFFFFF,#12141A);"));

    let malformed =
        format!("%%{{init: {{\"themeVariables\": {{\"accentColor\": \"#1234\"}}}}}}%%\n{FLOW}");
    let svg = renderer
        .render_with(&malformed, &default(Some(ColorScheme::Auto)))
        .unwrap();
    assert!(style_sheet(&svg).contains("--terminalBkg:light-dark(#0969C3,#1072CD);"));
}

#[test]
fn a_configured_dark_theme_chooses_the_dark_tone() {
    let config = Value::from(serde_json::json!({ "theme": "redux-dark-color" }));
    let renderer = Renderer::new(&config);
    let svg = renderer.render_with(FLOW, &default(None)).unwrap();
    assert!(style_sheet(&svg).contains("--mainBkg:#242831;"));
    assert!(style_sheet(&svg).contains("--terminalBkg:#1072CD;"));
    assert!(!svg.contains("data-flow-style"));
    // A directive that sets the theme does the same.
    let text = format!("%%{{init: {{\"theme\": \"redux-dark-color\"}}}}%%\n{FLOW}");
    let directed = Renderer::new(&Value::empty_object())
        .render_with(&text, &default(None))
        .unwrap();
    assert!(style_sheet(&directed).contains("--mainBkg:#242831;"));
}

#[test]
fn the_users_theme_variables_and_classes_keep_the_last_word() {
    let config = Value::from(serde_json::json!({
        "themeVariables": { "mainBkg": "#fafafa", "lineColor": "#ff0000" }
    }));
    let renderer = Renderer::new(&config);
    let svg = renderer.render_with(FLOW, &default(None)).unwrap();
    let sheet = style_sheet(&svg);
    assert!(sheet.contains("--mainBkg:#fafafa;"));
    assert!(sheet.contains("--lineColor:#ff0000;"));
    assert!(sheet.contains("--nodeBorder:#7C8698;"));
    assert!(!sheet.contains("#F6F7F9"));

    let classed = format!("{FLOW}  classDef hot fill:#f96,stroke:#333\n  class A hot\n");
    let svg = Renderer::new(&Value::empty_object())
        .render_with(&classed, &default(None))
        .unwrap();
    let sheet = style_sheet(&svg);
    let role = sheet
        .find("#d [data-role=\"terminal\"].node rect")
        .expect("the role's rule");
    let class = sheet.find("#d .hot rect{").expect("the class's rule");
    assert!(role < class, "the class rule comes after the role's");
    assert!(sheet[class..].starts_with("#d .hot rect{fill:#f96 !important;"));
}

#[test]
fn the_draw_animation_works() {
    let renderer = Renderer::new(&Value::empty_object());
    let options = RenderOptions {
        animation: Some(ferrigura::Animation::default()),
        ..default(None)
    };
    let svg = renderer.render_with(FLOW, &options).unwrap();
    assert!(svg.contains("data-role=\"terminal\""));
    assert!(svg.contains("@keyframes"));
}

/// A state diagram with every role, a labeled transition, two transitions into the end, a
/// composite state, concurrent regions and a note.
const STATES: &str = "stateDiagram-v2\n  state check <<choice>>\n  state split <<fork>>\n  state merge <<join>>\n  [*] --> Draft\n  Draft --> check : submit\n  check --> Published : approve\n  check --> Rejected : reject\n  Published --> split\n  split --> Indexing\n  split --> Mailing\n  Indexing --> merge\n  Mailing --> merge\n  merge --> Live\n  state Live {\n    [*] --> Shown\n    Shown --> Hidden\n    --\n    [*] --> Counted\n  }\n  Live --> [*]\n  Rejected --> [*]\n  note right of Draft : Written by the author\n";

#[test]
fn a_state_diagram_draws_roles_and_layout() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(STATES, &default(None)).unwrap();
    assert!(svg.contains("class=\"statediagram\""));
    // The roles: the start states, the end states, the choice, the fork and the join.
    let nodes = nodes(&svg);
    assert_eq!(nodes.matches("data-role=\"terminal\"").count(), 3 + 2);
    assert_eq!(nodes.matches("data-role=\"decision\"").count(), 1);
    assert_eq!(nodes.matches("data-role=\"junction\"").count(), 2);
    // The default's own arrowhead under the barb's ids, no palette, and the soft shadow.
    assert!(svg.contains("M 0 0 L 10 4.5 L 0 9 L 2.25 4.5 z"));
    assert!(!svg.contains("data-color-id"));
    assert!(svg.contains("stdDeviation=\"1.5\""));
    let sheet = style_sheet(&svg);
    for rule in [
        "#d .edge-thickness-normal,#d .transition{stroke-width:1.5px;}",
        "#d .statediagram-state rect.basic,#d .statediagram-state rect.title-state{rx:8px;ry:8px;}",
        "#d [data-look].statediagram-cluster rect.inner{fill:none;stroke:none;}",
        "stroke-dasharray:4 4;",
        "#d [data-role=\"junction\"].node path{fill:var(--lineColor);",
        "--terminalBkg:#0969C3;",
        "--titleColor:#4A5364;",
        "--noteBkgColor:#FFF6E5;",
        "--stateBorder:#7C8698;",
    ] {
        assert!(sheet.contains(rule), "{rule}");
    }
}

#[test]
fn each_transition_into_an_end_state_meets_one_of_its_own() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(STATES, &default(None)).unwrap();
    assert_eq!(
        nodes(&svg).matches("-state-root_end-").count(),
        2,
        "one end state for each of the two transitions"
    );
}

#[test]
fn a_composite_class_colors_the_frame_and_title_separately() {
    let source = "stateDiagram-v2\nclassDef pinned fill:#111827,stroke:#F59E0B,color:#F9FAFB\nstate Split {\n[*] --> Left\n--\n[*] --> Right\n}\nclass Split pinned\n";
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(source, &default(None)).unwrap();
    let sheet = style_sheet(&svg);
    assert!(svg.contains(">Split</tspan>"));
    assert!(
        sheet.contains(
            ".pinned.statediagram-cluster &gt; g &gt; rect.outer{fill:#111827 !important;"
        )
    );
    assert!(sheet.contains(
        ".pinned.statediagram-cluster &gt; .cluster-label text{fill:#F9FAFB !important;"
    ));
    assert!(sheet.contains(".pinned:where(:not(.statediagram-cluster)) &gt; *,"));
}

#[test]
fn a_composite_state_has_its_title_in_a_gap_in_the_top_border() {
    let text = "stateDiagram-v2\n  [*] --> Work\n  state Work {\n    [*] --> Load\n    Load --> Save\n  }\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(text, &default(None))
        .unwrap();
    let group = &svg[svg.find("statediagram-cluster").expect("the composite")..];
    let outer = &group[group.find("<rect class=\"outer\"").expect("its frame")..];
    let number = |name: &str| -> f64 { attribute_values(outer, name)[0].parse().unwrap() };
    let (x, y) = (number("x"), number("y"));
    let marker = "<g class=\"cluster-label\" transform=\"translate(";
    let rest = &group[group.find(marker).expect("the title") + marker.len()..];
    let (tx, rest) = rest.split_once(", ").unwrap();
    let ty = &rest[..rest.find(')').unwrap()];
    assert_eq!(tx.parse::<f64>().unwrap() - x, 24.0);
    assert_eq!(ty.parse::<f64>().unwrap() - y, -12.0);
    assert!(
        outer
            .split_once("/>")
            .unwrap()
            .0
            .contains("stroke-dasharray=\"6 ")
    );
}

#[test]
fn a_state_label_is_centered() {
    let text = "stateDiagram-v2\n  [*] --> Idle\n";
    let renderer = Renderer::new(&Value::empty_object());
    let first_x = |svg: &str| -> f64 {
        let idle = &svg[svg.find("-state-Idle-").expect("the state")..];
        let tspan = &idle[idle.find("<tspan").expect("its text")..];
        attribute_values(tspan, "x")[0].parse().unwrap()
    };
    assert!(first_x(&renderer.render_with(text, &default(None)).unwrap()) < 0.0);
}

#[test]
fn the_state_diagrams_dark_set_and_user_styles_apply() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer
        .render_with(STATES, &default(Some(ColorScheme::Dark)))
        .unwrap();
    let sheet = style_sheet(&svg);
    assert!(sheet.contains("--terminalBkg:#1072CD;"));
    assert!(sheet.contains("--compositeBackground:#191C23;"));
    let both = renderer
        .render_with(STATES, &default(Some(ColorScheme::Auto)))
        .unwrap();
    assert!(style_sheet(&both).contains("light-dark("));

    let config = Value::from(serde_json::json!({
        "themeVariables": { "transitionColor": "#ff0000", "noteBkgColor": "#ffffcc" }
    }));
    let svg = Renderer::new(&config)
        .render_with(STATES, &default(None))
        .unwrap();
    let sheet = style_sheet(&svg);
    assert!(sheet.contains("--transitionColor:#ff0000;"));
    assert!(sheet.contains("--noteBkgColor:#ffffcc;"));

    let classed = format!("{STATES}  classDef hot fill:#f96\n  class Draft hot\n");
    let svg = renderer.render_with(&classed, &default(None)).unwrap();
    let sheet = style_sheet(&svg);
    let role = sheet.find("[data-role=").expect("a role's rule");
    let class = sheet.find("#d .hot &gt; *{").expect("the class's rule");
    assert!(role < class, "the class rule comes after the roles'");
}

#[test]
fn an_edge_meets_a_group_in_the_middle_of_its_side() {
    // ELK keeps the ports of a group at the start of its side; the default's placement moves them
    // to the middle, so that the edges into and out of the group run straight down its axis.
    let text = "flowchart TB\n  S((start)) --> G\n  subgraph G [Group]\n    A --> B\n  end\n  G --> E[End]\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(text, &default(None))
        .unwrap();
    let frame = &svg[svg.find("<g class=\"cluster ").expect("the group")..];
    let rect = &frame[frame.find("<rect").expect("its frame")..];
    let number = |name: &str| -> f64 { attribute_values(rect, name)[0].parse().unwrap() };
    let middle = number("x") + number("width") / 2.0;
    for id in ["L_S_G_0", "L_G_E_0"] {
        // The circle's outline meets the edge a hair off its axis.
        for (x, _) in route(&svg, id) {
            assert!((x - middle).abs() <= 1e-3, "{id}: {x} against {middle}");
        }
    }
}

#[test]
fn a_chain_through_a_group_stays_on_one_axis() {
    // The group's own layout places the way on inside before the layout around it: the node
    // outside stands on the line of the port the chain crosses, and the edge runs straight through
    // the frame instead of turning beside the edge out of the group.
    let renderer = Renderer::new(&Value::empty_object());
    let text = "flowchart TD\n  A --> B\n  subgraph S\n    B --> C\n  end\n  C --> D\n  S --> E\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    for edge in ["L_A_B_0", "L_B_C_0", "L_C_D_0"] {
        assert!(runs_straight_down(&svg, edge), "{edge} bends");
    }
    assert!(!runs_straight_down(&svg, "L_S_E_0"));
    // The same in a state diagram, through a composite state.
    let text = "stateDiagram-v2\n  A --> S1\n  state Comp {\n    S1 --> S2\n  }\n  S2 --> B\n  Comp --> C\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    for edge in ["edge0", "edge1", "edge2"] {
        assert!(runs_straight_down(&svg, edge), "{edge} bends");
    }
    // Edges out of a group's nodes next to an edge out of the group itself: the ports they cross
    // stay where the group's layout put them, and each edge runs straight on.
    let text = "flowchart TD\n  P1 --> G\n  subgraph G\n    P2\n    P3\n  end\n  P2 --> P4\n  P3 --> P6\n  G --> P5\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    for edge in ["L_P2_P4_0", "L_P3_P6_0"] {
        assert!(runs_straight_down(&svg, edge), "{edge} bends");
    }
}

/// Two concurrency regions, each with two labeled transitions between the same two states.
const REGIONS: &str = "stateDiagram-v2\n  [*] --> Active\n  state Active {\n    [*] --> NumLockOff\n    NumLockOff --> NumLockOn : EvNumLockPressed\n    NumLockOn --> NumLockOff : EvNumLockPressed\n    --\n    [*] --> CapsLockOff\n    CapsLockOff --> CapsLockOn : EvCapsLockPressed\n    CapsLockOn --> CapsLockOff : EvCapsLockPressed\n  }\n  Active --> [*]\n";

/// The frames of the concurrency regions of a state diagram: their `x`, `y`, width and height.
fn region_frames(svg: &str) -> Vec<(f64, f64, f64, f64)> {
    svg.match_indices("<rect class=\"divider\"")
        .map(|(at, _)| {
            let rect = &svg[at..];
            let rect = &rect[..rect.find("/>").expect("the rect's end")];
            let number = |name: &str| -> f64 { attribute_values(rect, name)[0].parse().unwrap() };
            (number("x"), number("y"), number("width"), number("height"))
        })
        .collect()
}

/// The middle of the state with the given id.
fn state_middle(svg: &str, id: &str) -> (f64, f64) {
    let group = &svg[svg.find(&format!("id=\"d-state-{id}-")).expect("the state")..];
    let marker = "transform=\"translate(";
    let rest = &group[group.find(marker).expect("its place") + marker.len()..];
    let (x, y) = rest[..rest.find(')').expect("the place's end")]
        .split_once(", ")
        .expect("two numbers");
    (x.parse().unwrap(), y.parse().unwrap())
}

#[test]
fn a_fan_out_of_a_composite_state_leaves_it_as_a_bundle_around_its_middle() {
    let renderer = Renderer::new(&Value::empty_object());
    let text = "stateDiagram-v2\n  [*] --> NotShooting : Pacifist\n  state NotShooting {\n    [*] --> Idle : Yet another long long label\n    Idle --> Configuring : EvConfig\n    Configuring --> Idle : EvConfig EvConfig EvConfig EvConfig\n  }\n  NotShooting --> A\n  NotShooting --> B\n  NotShooting --> C\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    // The transitions to `A`, `B` and `C`: the middle one runs straight down from the middle of
    // the composite, the outer two leave 20 beside it and turn alike.
    let [a, b, c] = ["edge4", "edge5", "edge6"].map(|id| route(&svg, id));
    assert!(runs_straight_down(&svg, "edge5"));
    assert!((b[0].0 - (a[0].0 + c[0].0) / 2.0).abs() <= 1.0);
    assert!(((c[0].0 - a[0].0) - 40.0).abs() <= 1.0);
    let turn = |route: &[(f64, f64)]| route[route.len() - 1].0 - route[0].0;
    assert!(
        (turn(&a) + turn(&c)).abs() <= 1.0,
        "{} {}",
        turn(&a),
        turn(&c)
    );
    assert!(turn(&a).abs() > 20.0);
    // The same out of a flowchart's subgraph.
    let text = "flowchart TD\n  subgraph S\n    X --> Y\n  end\n  S --> A\n  S --> B\n  S --> C\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let [a, b, c] = ["L_S_A_0", "L_S_B_0", "L_S_C_0"].map(|id| route(&svg, id));
    assert!(runs_straight_down(&svg, "L_S_B_0"));
    assert!((b[0].0 - (a[0].0 + c[0].0) / 2.0).abs() <= 1.0);
    assert!((turn(&a) + turn(&c)).abs() <= 1.0);
}

#[test]
fn concurrency_regions_stand_side_by_side_around_their_states() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(REGIONS, &default(None)).unwrap();
    let frames = region_frames(&svg);
    assert_eq!(frames.len(), 2);
    // Side by side across the flow, as the default puts them, not one above the other.
    let (left, right) = (frames[0], frames[1]);
    assert_eq!(left.1, right.1);
    assert!(left.0 + left.2 < right.0, "{frames:?}");
    // The states stand in the middle of their region.
    for (frame, states) in [
        (left, ["NumLockOff", "NumLockOn"]),
        (right, ["CapsLockOff", "CapsLockOn"]),
    ] {
        let middle = frame.0 + frame.2 / 2.0;
        for state in states {
            let x = state_middle(&svg, state).0;
            assert!((x - middle).abs() < 1.0, "{state}: {x} against {middle}");
        }
    }
    // Three regions stand in one row too, where the default starts a second row.
    let three = "stateDiagram-v2\n  state Active {\n    [*] --> A\n    --\n    [*] --> B\n    --\n    [*] --> C\n  }\n";
    let rows = |svg: &str| {
        let mut tops: Vec<f64> = region_frames(svg).iter().map(|frame| frame.1).collect();
        tops.sort_by(f64::total_cmp);
        tops.dedup();
        tops.len()
    };
    assert_eq!(
        rows(&renderer.render_with(three, &default(None)).unwrap()),
        1
    );
}

#[test]
fn regions_whose_states_run_from_left_to_right_stand_one_above_the_other() {
    let text = "stateDiagram-v2\n  state Active {\n    direction LR\n    [*] --> A\n    A --> B\n    --\n    direction LR\n    [*] --> C\n    C --> D\n  }\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(text, &default(None))
        .unwrap();
    let mut frames = region_frames(&svg);
    frames.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].0, frames[1].0);
    assert!(frames[0].1 + frames[0].3 < frames[1].1, "{frames:?}");
}

#[test]
fn a_branch_beside_a_choice_leaves_from_its_side_tip() {
    let text = "stateDiagram-v2\n  state check <<choice>>\n  [*] --> Received\n  Received --> check\n  check --> Accepted : valid\n  check --> Rejected : invalid\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(text, &default(None))
        .unwrap();
    let (x, y) = state_middle(&svg, "check");
    for (edge, target, side) in [("edge2", "Accepted", -1.0), ("edge3", "Rejected", 1.0)] {
        // Out of the tip of a choice 28 wide, across, one turn, and down into the state.
        let points = route(&svg, edge);
        assert_eq!(points.len(), 3, "{edge}: {points:?}");
        assert!((points[0].0 - (x + side * 14.0)).abs() < 1e-3, "{edge}");
        assert!((points[0].1 - y).abs() < 1e-3, "{edge}");
        assert!((points[1].1 - y).abs() < 1e-3, "{edge}");
        assert!((points[1].0 - points[2].0).abs() < 1e-6, "{edge}");
        let goal = state_middle(&svg, target).0;
        assert!((points[2].0 - goal).abs() <= 1.0, "{edge}");
    }
}

#[test]
fn two_labeled_transitions_between_two_states_stand_on_both_sides_of_them() {
    let renderer = Renderer::new(&Value::empty_object());
    // Short labels leave room for both transitions to run straight.
    let text = "stateDiagram-v2\n  a --> b : Start\n  a --> b : Stop\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let middle = state_middle(&svg, "a").0;
    assert_eq!(middle, state_middle(&svg, "b").0);
    let mut lines = Vec::new();
    for edge in ["edge0", "edge1"] {
        let points = route(&svg, edge);
        assert!(
            points
                .iter()
                .all(|point| (point.0 - points[0].0).abs() < 1e-6),
            "{edge} bends: {points:?}"
        );
        lines.push(points[0].0 - middle);
    }
    lines.sort_by(f64::total_cmp);
    assert!((lines[0] + lines[1]).abs() < 1e-6, "{lines:?}");
    assert!(lines[1] > 10.0, "{lines:?}");
    // Long labels: the transitions turn out around the states alike, neither runs straight past
    // the other's label.
    let svg = renderer.render_with(REGIONS, &default(None)).unwrap();
    let middle = state_middle(&svg, "NumLockOff").0;
    let reach = |edge: &str| {
        route(&svg, edge)
            .iter()
            .map(|point| (point.0 - middle).abs())
            .fold(0.0_f64, f64::max)
    };
    assert!((reach("edge2") - reach("edge3")).abs() < 1.0);
}

#[test]
fn a_state_with_descriptions_keeps_its_room() {
    // The rows start 16 from the outline at the left, the box is at least as wide as a plain
    // state (120 plus 8 on each side), 10 lies above the title, and the divider runs from edge to
    // edge.
    let text = "stateDiagram-v2\n  state \"Waiting for input\" as W\n  W : entry / reset timer\n  W : exit / stop timer\n  [*] --> W\n";
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let state = &svg[svg.find("-state-W-").expect("the state")..];
    let outline = &state[state
        .find("class=\"outer title-state\"")
        .expect("the outline")..];
    let outline = &outline[..outline.find("/>").expect("the outline's end")];
    let number =
        |part: &str, name: &str| -> f64 { attribute_values(part, name)[0].parse().unwrap() };
    let (x, y, width) = (
        number(outline, "x"),
        number(outline, "y"),
        number(outline, "width"),
    );
    let label = &state[state.find("class=\"label\"").expect("the label")..];
    let place = &label[label.find("translate(").expect("its place") + "translate(".len()..];
    let place = &place[..place.find(')').expect("the place's end")];
    let (label_x, label_y): (f64, f64) = {
        let (a, b) = place.split_once(", ").expect("two numbers");
        (a.parse().unwrap(), b.parse().unwrap())
    };
    assert!(
        (label_x - x - 16.0).abs() < 1e-6,
        "left room: {}",
        label_x - x
    );
    assert!(
        (label_y - y - 10.0).abs() < 1e-6,
        "room above: {}",
        label_y - y
    );
    assert!(width >= 136.0, "width: {width}");
    let divider = &state[state.find("class=\"divider\"").expect("the divider")..];
    assert!((number(divider, "x1") - x).abs() < 1e-6);
    assert!((number(divider, "x2") - (x + width)).abs() < 1e-6);
}

/// A chain of three states with a note on each side.
const NOTES: &str = "stateDiagram-v2\n  [*] --> Pending\n  Pending --> Paid : pay\n  note right of Pending\n    Waits for the payment\n    for at most 7 days.\n  end note\n  Paid --> Shipped : ship\n  note left of Shipped : Tracked by the carrier\n  Shipped --> [*]\n";

/// The box of the state with the given id: its `x`, `y`, width and height.
fn state_box(svg: &str, id: &str) -> (f64, f64, f64, f64) {
    let prefix = format!("id=\"d-state-{id}-");
    let at = svg
        .match_indices(&prefix)
        .map(|(at, _)| at)
        .find(|&at| {
            let rest = &svg[at + prefix.len()..];
            let digits = rest.find('"').expect("the id's end");
            rest[..digits].bytes().all(|byte| byte.is_ascii_digit())
        })
        .expect("the state");
    let group = &svg[at..];
    let (x, y) = state_middle(group, id);
    let rect = &group[group.find("<rect").expect("its outline")..];
    let rect = &rect[..rect.find("/>").expect("the rect's end")];
    let number = |name: &str| -> f64 { attribute_values(rect, name)[0].parse().unwrap() };
    let (width, height) = (number("width"), number("height"));
    (x - width / 2.0, y - height / 2.0, width, height)
}

/// The box of the notes of the state with the given id: the frame of their group.
fn note_box(svg: &str, id: &str) -> (f64, f64, f64, f64) {
    let group = &svg[svg
        .find(&format!(
            "<g class=\"note-cluster\" id=\"d-state-{id}----parent-"
        ))
        .expect("the note's group")..];
    let rect = &group[group.find("<rect").expect("its frame")..];
    let rect = &rect[..rect.find("/>").expect("the rect's end")];
    let number = |name: &str| -> f64 { attribute_values(rect, name)[0].parse().unwrap() };
    (number("x"), number("y"), number("width"), number("height"))
}

#[test]
fn a_note_stands_beside_its_state_and_the_chain_on_one_axis() {
    let svg = Renderer::new(&Value::empty_object())
        .render_with(NOTES, &default(None))
        .unwrap();
    let chain = ["Pending", "Paid", "Shipped"].map(|id| state_box(&svg, id));
    let axis = chain[0].0 + chain[0].2 / 2.0;
    for state in chain {
        assert!((state.0 + state.2 / 2.0 - axis).abs() < 1e-6, "{chain:?}");
    }
    // The transitions of the chain run straight down the axis.
    for edge in ["edge1", "edge3"] {
        for (x, _) in route(&svg, edge) {
            assert!((x - axis).abs() < 1e-6, "{edge} bends");
        }
    }
    // `right of` to the right of its state, `left of` to the left, both at the state's height and
    // clear of every state and transition.
    let (pending, shipped) = (chain[0], chain[2]);
    let right = note_box(&svg, "Pending");
    assert!(right.0 > pending.0 + pending.2 + 8.0, "{right:?}");
    let left = note_box(&svg, "Shipped");
    assert!(left.0 + left.2 < shipped.0 - 8.0, "{left:?}");
    for (note, state) in [(right, pending), (left, shipped)] {
        let middle = note.1 + note.3 / 2.0;
        assert!((middle - (state.1 + state.3 / 2.0)).abs() < 1e-6);
        for other in chain {
            let apart = note.0 + note.2 < other.0
                || other.0 + other.2 < note.0
                || note.1 + note.3 < other.1
                || other.1 + other.3 < note.1;
            assert!(apart, "{note:?} touches {other:?}");
        }
        for edge in ["edge0", "edge1", "edge3", "edge5"] {
            for (x, _) in route(&svg, edge) {
                assert!(x < note.0 || x > note.0 + note.2, "{edge} meets {note:?}");
            }
        }
    }
    // The connector runs straight across from the state to its note.
    let id = attribute_values(&svg, "data-id")
        .into_iter()
        .find(|id| id.starts_with("Pending-Pending----note-"))
        .expect("the connector");
    let connector = route(&svg, id);
    assert_eq!(connector.len(), 2, "{connector:?}");
    assert_eq!(connector[0].1, connector[1].1);
    assert_eq!(connector[0].0, pending.0 + pending.2);
    assert_eq!(connector[1].0, right.0);
}

#[test]
fn a_note_stands_below_or_above_its_state_from_left_to_right() {
    let text = NOTES.replace("stateDiagram-v2\n", "stateDiagram-v2\n  direction LR\n");
    let svg = Renderer::new(&Value::empty_object())
        .render_with(&text, &default(None))
        .unwrap();
    let (pending, shipped) = (state_box(&svg, "Pending"), state_box(&svg, "Shipped"));
    let axis = pending.1 + pending.3 / 2.0;
    assert!((shipped.1 + shipped.3 / 2.0 - axis).abs() < 1e-6);
    // `right of` below, `left of` above, centered on the state.
    let below = note_box(&svg, "Pending");
    assert!(below.1 > pending.1 + pending.3 + 8.0, "{below:?}");
    assert!((below.0 + below.2 / 2.0 - (pending.0 + pending.2 / 2.0)).abs() < 1e-6);
    let above = note_box(&svg, "Shipped");
    assert!(above.1 + above.3 < shipped.1 - 8.0, "{above:?}");
}

#[test]
fn a_composite_state_holds_the_notes_of_its_states() {
    let text = "stateDiagram-v2\n  [*] --> Work\n  state Work {\n    [*] --> Load\n    Load --> Save\n    note right of Load : Reads the input\n  }\n  Work --> [*]\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(text, &default(None))
        .unwrap();
    let group = &svg[svg.find("statediagram-cluster").expect("the composite")..];
    let outer = &group[group.find("<rect class=\"outer\"").expect("its frame")..];
    let number = |name: &str| -> f64 { attribute_values(outer, name)[0].parse().unwrap() };
    let frame = (number("x"), number("y"), number("width"), number("height"));
    let note = note_box(&svg, "Load");
    let load = state_box(&svg, "Load");
    assert!(note.0 > load.0 + load.2, "{note:?}");
    assert!(
        note.0 >= frame.0 && note.0 + note.2 <= frame.0 + frame.2,
        "{note:?} {frame:?}"
    );
    assert!(
        note.1 >= frame.1 && note.1 + note.3 <= frame.1 + frame.3,
        "{note:?} {frame:?}"
    );
}

#[test]
fn a_note_keeps_room_on_its_own_side_only() {
    let renderer = Renderer::new(&Value::empty_object());
    let plain = "stateDiagram-v2\n  [*] --> Work\n  state Work {\n    [*] --> Load\n    Load --> Save\n    --\n    [*] --> Count\n    Count --> Report\n  }\n  Work --> [*]\n";
    let gap = |svg: &str| {
        let mut frames = region_frames(svg);
        assert_eq!(frames.len(), 2);
        frames.sort_by(|a, b| a.0.total_cmp(&b.0));
        frames[1].0 - (frames[0].0 + frames[0].2)
    };
    let without = gap(&renderer.render_with(plain, &default(None)).unwrap());
    // A note right of `Load` keeps no room on the left of `Load`: the regions stand as close as
    // without it, whichever side of its region's neighbor it is on.
    for side in ["right", "left"] {
        let noted = plain.replace(
            "    Load --> Save\n",
            &format!("    Load --> Save\n    note {side} of Load : Reads the input file\n"),
        );
        let svg = renderer.render_with(&noted, &default(None)).unwrap();
        assert_eq!(gap(&svg), without, "{side}");
        let (note, load) = (note_box(&svg, "Load"), state_box(&svg, "Load"));
        if side == "right" {
            assert!(note.0 > load.0 + load.2, "{note:?}");
        } else {
            assert!(note.0 + note.2 < load.0, "{note:?}");
        }
    }
    // The same holds for a self-loop.
    let looped = plain.replace(
        "    Load --> Save\n",
        "    Load --> Save\n    Load --> Load : retry\n",
    );
    assert_eq!(
        gap(&renderer.render_with(&looped, &default(None)).unwrap()),
        without
    );
}

/// The frame of the first composite state of an SVG: its `x`, `y`, width and height.
fn composite_frame(svg: &str) -> (f64, f64, f64, f64) {
    let group = &svg[svg.find("statediagram-cluster").expect("the composite")..];
    let outer = &group[group.find("<rect class=\"outer\"").expect("its frame")..];
    let number = |name: &str| -> f64 { attribute_values(outer, name)[0].parse().unwrap() };
    (number("x"), number("y"), number("width"), number("height"))
}

#[test]
fn a_note_stands_beside_its_composite_state() {
    let text = "stateDiagram-v2\n  [*] --> Work\n  state Work {\n    [*] --> Load\n    Load --> Save\n  }\n  note right of Work : Runs every night\n  Work --> Done\n  Done --> [*]\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(text, &default(None))
        .unwrap();
    let frame = composite_frame(&svg);
    let note = note_box(&svg, "Work");
    // 32 right of the frame, centered on it, with a straight connector between them.
    assert!(
        (note.0 - (frame.0 + frame.2 + 32.0)).abs() < 1e-6,
        "{note:?} {frame:?}"
    );
    let middle = |bbox: (f64, f64, f64, f64)| bbox.1 + bbox.3 / 2.0;
    assert!(
        (middle(note) - middle(frame)).abs() < 1e-6,
        "{note:?} {frame:?}"
    );
    let connector = route(&svg, "Work-Work----note-3");
    assert_eq!(connector.len(), 2);
    assert!(
        (connector[0].1 - connector[1].1).abs() < 1e-6,
        "{connector:?}"
    );
    assert!(
        (connector[0].0 - (frame.0 + frame.2)).abs() < 1e-6,
        "{connector:?}"
    );
}

#[test]
fn two_notes_on_one_side_of_a_state_stand_in_a_column() {
    let text = "stateDiagram-v2\n  [*] --> Pending\n  Pending --> Paid\n  note right of Pending : Waits for the payment\n  note right of Pending : Expires after a week\n  Paid --> [*]\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(text, &default(None))
        .unwrap();
    let pending = state_box(&svg, "Pending");
    let column = note_box(&svg, "Pending");
    // Beside the state, one above the other, centered together on the state.
    assert!(
        (column.0 - (pending.0 + pending.2 + 32.0)).abs() < 1e-6,
        "{column:?}"
    );
    assert!(column.3 > pending.3 + 8.0, "{column:?} {pending:?}");
    let middle = |bbox: (f64, f64, f64, f64)| bbox.1 + bbox.3 / 2.0;
    assert!((middle(column) - middle(pending)).abs() < 1e-6);
    // Each connector runs straight across from the state's side, the first above the second.
    let [first, second] =
        ["Pending-Pending----note-2", "Pending-Pending----note-3"].map(|id| route(&svg, id));
    for connector in [&first, &second] {
        assert_eq!(connector.len(), 2);
        assert!(
            (connector[0].1 - connector[1].1).abs() < 1e-6,
            "{connector:?}"
        );
        assert!((connector[0].0 - (pending.0 + pending.2)).abs() < 1e-6);
        assert!(connector[0].1 > pending.1 && connector[0].1 < pending.1 + pending.3);
    }
    assert!(first[0].1 < second[0].1);
}

#[test]
fn a_self_loop_on_a_group_stands_beside_its_frame() {
    let renderer = Renderer::new(&Value::empty_object());
    // A subgraph: on the right of its frame, around its middle.
    let text = "flowchart TD\n  A --> G\n  subgraph G [Worker]\n    X --> Y\n  end\n  G -->|retry| G\n  G --> Z\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let group = &svg[svg
        .find("<g class=\"cluster \" id=\"d-G\"")
        .expect("the subgraph")..];
    let number = |name: &str| -> f64 { attribute_values(group, name)[0].parse().unwrap() };
    let frame = (number("x"), number("y"), number("width"), number("height"));
    let middle = (frame.0 + frame.2 / 2.0, frame.1 + frame.3 / 2.0);
    let (loop_box, _) = assert_loop_beside(&svg, "L_G_G_0", middle, LoopSide::Right, 20.0);
    assert!(
        (loop_box.0 - (frame.0 + frame.2)).abs() < 1e-6,
        "{loop_box:?}"
    );
    // A composite state: the same.
    let text = "stateDiagram-v2\n  [*] --> Work\n  state Work {\n    [*] --> Load\n    Load --> Save\n  }\n  Work --> Work : again\n  Work --> [*]\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let frame = composite_frame(&svg);
    let middle = (frame.0 + frame.2 / 2.0, frame.1 + frame.3 / 2.0);
    let (loop_box, _) = assert_loop_beside(&svg, "edge3", middle, LoopSide::Right, 20.0);
    assert!(
        (loop_box.0 - (frame.0 + frame.2)).abs() < 1e-6,
        "{loop_box:?}"
    );
}

#[test]
fn more_self_loops_than_free_sides_share_them() {
    let renderer = Renderer::new(&Value::empty_object());
    // Three loops: two one after the other on the right, the third on the left.
    let text = "flowchart TD\n  A[Start] --> W[Worker]\n  W -->|retry| W\n  W -->|refresh| W\n  W -->|poll| W\n  W --> D[Done]\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let (x, y) = node_middle(&svg, "W");
    let (width, height) = node_size(&svg, "W");
    let [retry, refresh, poll] = ["L_W_W_0", "L_W_W_2", "L_W_W_3"].map(|id| route(&svg, id));
    for (route, above) in [(&retry, true), (&refresh, false)] {
        assert_eq!(route.len(), 4, "{route:?}");
        assert!((route[0].0 - (x + width / 2.0)).abs() < 1e-6, "{route:?}");
        let middle = (route[0].1 + route[3].1) / 2.0;
        assert!((middle - (y + if above { -1.0 } else { 1.0 } * height / 4.0)).abs() < 1e-6);
    }
    assert!((poll[0].0 - (x - width / 2.0)).abs() < 1e-6, "{poll:?}");
    // The labels stand past their loops, apart.
    let (retry_label, refresh_label) =
        (label_middle(&svg, "L_W_W_0"), label_middle(&svg, "L_W_W_2"));
    assert!(retry_label.0 > x + width / 2.0 + 32.0 && refresh_label.0 > x + width / 2.0 + 32.0);
    assert!(
        refresh_label.1 - retry_label.1 >= 20.0,
        "{retry_label:?} {refresh_label:?}"
    );
    assert!(runs_straight_down(&svg, "L_A_W_0") && runs_straight_down(&svg, "L_W_D_0"));

    // A state with a note on the right takes both loops on the left.
    let text = "stateDiagram-v2\n  [*] --> Pending\n  Pending --> Pending : retry\n  Pending --> Pending : remind\n  Pending --> Paid\n  note right of Pending : Waits for the payment\n  Paid --> [*]\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let pending = state_box(&svg, "Pending");
    for id in ["edge1", "edge2"] {
        let route = route(&svg, id);
        assert!(route.iter().all(|p| p.0 <= pending.0 + 1e-6), "{route:?}");
    }
    assert!(note_box(&svg, "Pending").0 > pending.0 + pending.2);

    // With notes on both sides, the loop stands on the top, at its right end.
    let text = "stateDiagram-v2\n  [*] --> Pending\n  Pending --> Pending : retry\n  Pending --> Paid\n  note left of Pending : Created by the shop\n  note right of Pending : Waits for the payment\n  Paid --> [*]\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let pending = state_box(&svg, "Pending");
    let route = route(&svg, "edge1");
    assert!(route.iter().all(|p| p.1 <= pending.1 + 1e-6), "{route:?}");
    assert!(
        (route[3].0 - (pending.0 + pending.2 - 4.0)).abs() < 1e-6,
        "{route:?}"
    );
    let label = label_middle(&svg, "edge1");
    assert!(label.1 < pending.1 - 32.0, "{label:?}");
}

/// A class diagram with an interface, an abstract class, an enumeration, a class without members,
/// an inheritance tree, a composition with cardinalities and a dependency.
const CLASSES: &str = "classDiagram\n  class Shape {\n    <<interface>>\n    +area() double\n  }\n  class Polygon {\n    <<abstract>>\n    #List~Point~ vertices\n    +area()* double\n    +count()$ int\n  }\n  class Kind {\n    <<enumeration>>\n    PLAIN\n    FANCY\n  }\n  class Square\n  Shape <|.. Polygon\n  Polygon <|-- Square\n  Polygon <|-- Triangle\n  Polygon \"1\" *-- \"3..*\" Point : corners\n  Polygon ..> Kind\n";

/// The middle of the class box with the given name.
fn class_middle(svg: &str, name: &str) -> (f64, f64) {
    let group = &svg[svg.find(&format!("-classId-{name}\"")).expect("the class")..];
    let marker = "transform=\"translate(";
    let rest = &group[group.find(marker).expect("its place") + marker.len()..];
    let (x, rest) = rest.split_once(", ").expect("x");
    let y = &rest[..rest.find(')').expect("y")];
    (x.parse().unwrap(), y.parse().unwrap())
}

/// The part of an SVG that draws the class box with the given name, up to the next node.
fn class_box(svg: &str, name: &str) -> String {
    let start = svg.find(&format!("-classId-{name}\"")).expect("the class");
    let rest = &svg[start..];
    let end = rest[1..]
        .find("<g class=\"node ")
        .map_or(rest.len(), |end| end + 1);
    rest[..end].to_owned()
}

#[test]
fn a_class_diagram_draws_roles_and_markers() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(CLASSES, &default(None)).unwrap();
    assert!(svg.contains("class=\"classDiagram\""));
    // The roles: an interface and an abstract class are one role, an enumeration another; other
    // classes are neutral and take no palette slot.
    let nodes = nodes(&svg);
    assert_eq!(nodes.matches("data-role=\"interface\"").count(), 2);
    assert_eq!(nodes.matches("data-role=\"enumeration\"").count(), 1);
    assert!(!svg.contains("data-color-id"));
    // The default's markers under the reference's ids, and the soft shadow.
    assert!(svg.contains("class=\"marker-hollow\""));
    assert!(svg.contains("class=\"marker-filled\""));
    assert!(svg.contains("class=\"marker-open\""));
    assert!(svg.contains("stdDeviation=\"1.5\""));
    let sheet = style_sheet(&svg);
    for rule in [
        "#d .edge-thickness-normal,#d .relation{stroke-width:1.5px;}",
        "#d .node line.divider{stroke:var(--classDivider);stroke-width:1px;}",
        "#d [data-role=\"interface\"].node .class-card .class-header{fill:var(--interfaceBkg);}",
        "#d .annotation-group text,#d .visibility text,#d .member-type text{fill:var(--titleColor);}",
        "--interfaceBkg:#DFEFFF;",
        "--enumerationBorder:#3F8F79;",
    ] {
        assert!(sheet.contains(rule), "{rule}");
    }
}

#[test]
fn a_class_box_draws_only_the_compartments_it_has() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(CLASSES, &default(None)).unwrap();
    let dividers = |name: &str| {
        class_box(&svg, name)
            .matches("<line class=\"divider\"")
            .count()
    };
    // A class without members is its name alone; an interface with methods only has one
    // compartment below its name; a class with both has two.
    assert_eq!(dividers("Square"), 0);
    assert_eq!(dividers("Shape"), 1);
    assert_eq!(dividers("Polygon"), 2);
    let square = class_box(&svg, "Square");
    let height: f64 = attribute_values(&square, "height")[0].parse().unwrap();
    assert!(height < 50.0, "{height}");
    // The corners are round.
    assert!(square.contains("rx=\"13\""));
}

#[test]
fn a_member_shows_its_visibility_static_and_abstract_marks() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(CLASSES, &default(None)).unwrap();
    let polygon = class_box(&svg, "Polygon");
    // The annotation is a line of its own above the name, and the generic type shows.
    assert!(polygon.contains("class=\"annotation-group text\""));
    assert!(polygon.contains("«abstract»"));
    assert!(polygon.contains(">List&lt;Point&gt;</tspan>"));
    // The marks stand in a column of their own.
    assert_eq!(polygon.matches("<g class=\"visibility").count(), 3);
    assert_eq!(polygon.matches("class=\"member-type\"").count(), 3);
    assert_eq!(polygon.matches("class=\"visibility public\"").count(), 2);
    // An abstract member is set in italics, a static one underlined.
    assert!(polygon.contains("font-style=\"italic\""));
    assert!(polygon.contains("text-decoration:underline"));
    // An enumeration's values have no marks, so no column.
    assert!(!class_box(&svg, "Kind").contains("class=\"visibility\""));
}

#[test]
fn the_general_end_of_a_relation_stands_above() {
    let renderer = Renderer::new(&Value::empty_object());
    let text = "classDiagram\n  Dog --|> Animal\n  Wheel --* Car\n  Car --o Fleet\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    assert!(class_middle(&svg, "Animal").1 < class_middle(&svg, "Dog").1);
    assert!(class_middle(&svg, "Car").1 < class_middle(&svg, "Wheel").1);
    assert!(class_middle(&svg, "Fleet").1 < class_middle(&svg, "Car").1);
}

#[test]
fn the_children_of_a_class_share_one_triangle() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(CLASSES, &default(None)).unwrap();
    let square = route(&svg, "id_Polygon_Square_2");
    let triangle = route(&svg, "id_Polygon_Triangle_3");
    // Both start at one point of the parent's side, the triangle's tip, near its middle: the
    // composition meets the middle, so the tip stands in the middle of its children's ends.
    assert_eq!(square[0], triangle[0]);
    let (x, _) = class_middle(&svg, "Polygon");
    assert!((square[0].0 - x).abs() <= 20.5, "{square:?} {x}");
}

#[test]
fn a_cardinality_stands_beside_its_end() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(CLASSES, &default(None)).unwrap();
    let points = route(&svg, "id_Polygon_Point_4");
    let marker = "<g class=\"edgeTerminals\" transform=\"translate(";
    let centres: Vec<(f64, f64)> = svg
        .match_indices(marker)
        .map(|(at, _)| {
            let rest = &svg[at + marker.len()..];
            let (x, rest) = rest.split_once(", ").unwrap();
            (
                x.parse().unwrap(),
                rest[..rest.find(')').unwrap()].parse().unwrap(),
            )
        })
        .collect();
    assert_eq!(centres.len(), 2);
    for end in [points[0], points[points.len() - 1]] {
        let distance = |p: (f64, f64)| (p.0 - end.0).hypot(p.1 - end.1);
        let (x, y) = centres
            .iter()
            .copied()
            .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
            .unwrap();
        // Near the end, beside the line and its diamond, not on them.
        assert!((y - end.1).abs() < 20.0, "{end:?} {x},{y}");
        assert!((x - end.0).abs() > 5.5 + 4.0, "{end:?} {x},{y}");
        assert!((x - end.0).abs() < 30.0, "{end:?} {x},{y}");
    }
}

#[test]
fn the_class_diagrams_dark_set_and_user_styles_apply() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer
        .render_with(CLASSES, &default(Some(ColorScheme::Dark)))
        .unwrap();
    assert!(style_sheet(&svg).contains("--interfaceBkg:#213449;"));
    let styled = format!("{CLASSES}  style Square fill:#FFE4E1,stroke:#C0392B\n");
    let svg = renderer.render_with(&styled, &default(None)).unwrap();
    let square = class_box(&svg, "Square");
    assert!(
        square.contains("class=\"outline\"")
            && square.contains("style=\"fill:#FFE4E1;stroke:#C0392B\""),
        "{square}"
    );
}

/// The side of a node a self-loop stands on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum LoopSide {
    Right,
    Left,
    Top,
}

/// Checks the self-loop with the given edge id against the middle `(x, y)` of its node: it leaves
/// and enters `side` `apart` around the middle of the side, stands 32 out, and its label stands
/// beside it, centered on it, clear of the loop. Returns the loop's box and the label's middle.
fn assert_loop_beside(
    svg: &str,
    id: &str,
    middle: (f64, f64),
    side: LoopSide,
    apart: f64,
) -> ((f64, f64, f64, f64), (f64, f64)) {
    let points = route(svg, id);
    assert_eq!(points.len(), 4, "{id}: {points:?}");
    let (first, last) = (points[0], points[3]);
    let (xs, ys): (Vec<f64>, Vec<f64>) = points.iter().copied().unzip();
    let (left, right) = (
        xs.iter().copied().fold(f64::MAX, f64::min),
        xs.iter().copied().fold(f64::MIN, f64::max),
    );
    let (top, bottom) = (
        ys.iter().copied().fold(f64::MAX, f64::min),
        ys.iter().copied().fold(f64::MIN, f64::max),
    );
    let label = label_middle(svg, id);
    match side {
        LoopSide::Right | LoopSide::Left => {
            assert!((first.0 - last.0).abs() < 1e-6, "{id}: {points:?}");
            assert!((last.1 - first.1 - apart).abs() < 1e-6, "{id}: {points:?}");
            assert!(((first.1 + last.1) / 2.0 - middle.1).abs() < 1e-6, "{id}");
            assert!((right - left - 32.0).abs() < 1e-6, "{id}: {points:?}");
            assert!((label.1 - middle.1).abs() < 1e-6, "{id}: {label:?}");
            if side == LoopSide::Right {
                assert!(
                    first.0 > middle.0 && label.0 > right + 8.0,
                    "{id}: {label:?}"
                );
            } else {
                assert!(
                    first.0 < middle.0 && label.0 < left - 8.0,
                    "{id}: {label:?}"
                );
            }
            assert!((label.0 - middle.0).abs() - (right - left) < 200.0, "{id}");
        }
        LoopSide::Top => {
            assert!((first.1 - last.1).abs() < 1e-6, "{id}: {points:?}");
            assert!((last.0 - first.0 - apart).abs() < 1e-6, "{id}: {points:?}");
            assert!(((first.0 + last.0) / 2.0 - middle.0).abs() < 1e-6, "{id}");
            assert!((bottom - top - 32.0).abs() < 1e-6, "{id}: {points:?}");
            assert!(first.1 < middle.1, "{id}: {points:?}");
            assert!(
                (label.1 - (top + bottom) / 2.0).abs() < 1e-6,
                "{id}: {label:?}"
            );
            assert!(label.0 > right + 8.0, "{id}: {label:?}");
        }
    }
    ((left, top, right - left, bottom - top), label)
}

/// Whether two boxes `(x, y, width, height)` share more than an edge.
fn boxes_meet(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// A flowchart with a loop on its first node.
const LOOP: &str = "flowchart TD\n  A[Retry] -->|again| A\n  A --> B[Done]\n";

#[test]
fn a_self_loop_stands_on_the_free_side_of_its_node() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(LOOP, &default(None)).unwrap();
    let (x, y) = node_middle(&svg, "A");
    let (width, _) = node_size(&svg, "A");
    let (loop_box, _) = assert_loop_beside(&svg, "L_A_A_0", (x, y), LoopSide::Right, 20.0);
    assert!(
        (loop_box.0 - (x + width / 2.0)).abs() < 1e-6,
        "{loop_box:?}"
    );
    // The edge along the flow stays on the axis, and the loop stays clear of the next node.
    assert!(runs_straight_down(&svg, "L_A_B_0"));
    let (bx, by) = node_middle(&svg, "B");
    let (bw, bh) = node_size(&svg, "B");
    assert!(!boxes_meet(
        loop_box,
        (bx - bw / 2.0, by - bh / 2.0, bw, bh)
    ));
    // From left to right, the loop stands on the top with its label at its right.
    let across = LOOP.replace("flowchart TD", "flowchart LR");
    let svg = renderer.render_with(&across, &default(None)).unwrap();
    assert_loop_beside(&svg, "L_A_A_0", node_middle(&svg, "A"), LoopSide::Top, 20.0);
}

#[test]
fn two_self_loops_stand_on_both_free_sides() {
    let text = "flowchart TD\n  A[Start] --> W[Worker]\n  W -->|retry| W\n  W -->|refresh| W\n  W --> D[Done]\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(text, &default(None))
        .unwrap();
    let middle = node_middle(&svg, "W");
    assert_loop_beside(&svg, "L_W_W_0", middle, LoopSide::Right, 20.0);
    assert_loop_beside(&svg, "L_W_W_2", middle, LoopSide::Left, 20.0);
    assert!(runs_straight_down(&svg, "L_A_W_0") && runs_straight_down(&svg, "L_W_D_0"));
}

#[test]
fn a_state_loops_beside_itself_and_beside_its_note() {
    let renderer = Renderer::new(&Value::empty_object());
    let text = "stateDiagram-v2\n  [*] --> Pending\n  Pending --> Pending : retry\n  Pending --> Paid : pay\n  Paid --> [*]\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let pending = state_box(&svg, "Pending");
    let middle = (pending.0 + pending.2 / 2.0, pending.1 + pending.3 / 2.0);
    // The loop uses the standard port pitch on a full-height state.
    assert_eq!(pending.3, state_box(&svg, "Paid").3);
    let (loop_box, _) = assert_loop_beside(&svg, "edge1", middle, LoopSide::Right, 20.0);
    assert!((loop_box.0 - (pending.0 + pending.2)).abs() < 1e-6);
    // A note on the right puts the loop on the left; the note keeps its place beside the state.
    let noted = text.replace(
        "Paid --> [*]\n",
        "Paid --> [*]\n  note right of Pending : waits for the payment\n",
    );
    let svg = renderer.render_with(&noted, &default(None)).unwrap();
    let pending = state_box(&svg, "Pending");
    let middle = (pending.0 + pending.2 / 2.0, pending.1 + pending.3 / 2.0);
    let (loop_box, _) = assert_loop_beside(&svg, "edge1", middle, LoopSide::Left, 20.0);
    let note = note_box(&svg, "Pending");
    assert!(note.0 > pending.0 + pending.2, "{note:?}");
    assert!(!boxes_meet(loop_box, note));
}

#[test]
fn a_class_loops_beside_itself_with_its_cardinalities_at_its_ends() {
    let text = "classDiagram\n  class Employee {\n    +String name\n    +Employee manager\n  }\n  Department \"1\" o-- \"*\" Employee : staffs\n  Employee \"*\" --> \"0..1\" Employee : reports to\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(text, &default(None))
        .unwrap();
    let middle = class_middle(&svg, "Employee");
    let id = "id_Employee_Employee_2";
    let (loop_box, label) = assert_loop_beside(&svg, id, middle, LoopSide::Right, 20.0);
    let points = route(&svg, id);
    let marker = "<g class=\"edgeTerminals\" transform=\"translate(";
    let centres: Vec<(f64, f64)> = svg
        .match_indices(marker)
        .map(|(at, _)| {
            let rest = &svg[at + marker.len()..];
            let (x, rest) = rest.split_once(", ").unwrap();
            (
                x.parse().unwrap(),
                rest[..rest.find(')').unwrap()].parse().unwrap(),
            )
        })
        .collect();
    // The start's cardinality above the loop's upper end, the end's below its lower end, both
    // beside the node and short of the label.
    for (end, above) in [(points[0], true), (points[3], false)] {
        let near = centres.iter().copied().find(|centre| {
            (centre.0 - end.0) > 0.0
                && (centre.0 - end.0) < loop_box.2
                && (centre.1 < end.1) == above
                && (centre.1 - end.1).abs() < 20.0
        });
        assert!(near.is_some(), "{end:?} {centres:?}");
        assert!(near.unwrap().0 < label.0);
    }
}

/// The texts of the inner tspans of an SVG: the words of its labels.
fn words(svg: &str) -> Vec<&str> {
    let marker = "class=\"text-inner-tspan\"";
    svg.match_indices(marker)
        .filter_map(|(at, _)| {
            let rest = &svg[at..];
            let start = rest.find('>')? + 1;
            Some(&rest[start..start + rest[start..].find('<')?])
        })
        .collect()
}

/// The width of the first rectangle of an SVG's nodes.
fn first_node_width(svg: &str) -> f64 {
    let nodes = nodes(svg);
    let rect = &nodes[nodes.find("<rect").expect("a rect")..];
    let marker = " width=\"";
    let rest = &rect[rect.find(marker).expect("a width") + marker.len()..];
    rest[..rest.find('"').expect("the end")]
        .parse()
        .expect("a number")
}

#[test]
fn a_word_stays_whole_in_the_label_of_a_state_and_a_node() {
    let renderer = Renderer::new(&Value::empty_object());
    let word = "WaitingForConfirmation";
    for text in [
        format!("stateDiagram-v2\n  {word} --> Done\n"),
        format!("flowchart TD\n  A[{word}] --> B[Done]\n"),
        format!("flowchart LR\n  A[{word}] --> B[Done]\n"),
    ] {
        let svg = renderer.render_with(&text, &default(None)).unwrap();
        assert!(words(&svg).contains(&word), "{svg}");
        assert!(first_node_width(&svg) > 150.0, "{text}");
    }
}

#[test]
fn a_label_still_wraps_between_words_and_an_absurd_word_breaks() {
    let renderer = Renderer::new(&Value::empty_object());
    let text = "flowchart TD\n  A[Send ConfirmationNotification now]\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    assert_eq!(words(&svg), ["Send", "ConfirmationNotification", "now"]);
    let url = "https://example.com/a/very/long/pasted/url/that/goes/on/and/on/forever/and/ever/and/ever/and/ever/and/ever";
    let text = format!("flowchart TD\n  A[{url}]\n");
    let svg = renderer.render_with(&text, &default(None)).unwrap();
    assert!(!words(&svg).contains(&url), "{svg}");
}

#[test]
fn a_word_stays_whole_in_an_edge_label() {
    let renderer = Renderer::new(&Value::empty_object());
    let word = "UnbelievablyLongEdgeLabelWordHere";
    let text = format!("flowchart TD\n  A -->|{word}| B\n");
    let svg = renderer.render_with(&text, &default(None)).unwrap();
    assert!(words(&svg).contains(&word), "{svg}");
}

#[test]
fn two_labeled_relations_between_two_classes_are_one_unit_beside_another_edge() {
    let renderer = Renderer::new(&Value::empty_object());
    // `User` has a third edge on the side of the two relations, and one of them runs against
    // the flow.
    let text = "classDiagram\n  class User { +String name }\n  class Team { +String title }\n  User \"*\" --> \"*\" Team : member of\n  Team \"1\" --> \"1\" User : led by\n  User --> Profile\n  Team --> Project\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let x = |name: &str| class_middle(&svg, name).0;
    // The two relations take the axis from the edge to `Profile`: they leave `User` around its
    // middle, the one with the flow runs straight down to `Team`, and `Profile` stands beside.
    let member = route(&svg, "id_User_Team_1");
    let led = route(&svg, "id_Team_User_2");
    let at_user = (member[0].0 + led[led.len() - 1].0) / 2.0;
    assert!((at_user - x("User")).abs() <= 1.0, "{at_user}");
    assert!(runs_straight_down(&svg, "id_User_Team_1"));
    assert!((x("Team") - x("User")).abs() <= 20.0);
    assert!((x("Profile") - x("User")).abs() > 40.0);
    assert!(!runs_straight_down(&svg, "id_User_Profile_3"));
}

/// An ER diagram with every cardinality, an identifying and a non-identifying relation, a
/// relation of an entity to itself, attributes with keys, comments and a generic type, and an
/// entity without attributes.
const ENTITIES: &str = "erDiagram\n  CUSTOMER ||--o{ ORDER : places\n  CUSTOMER }|..|{ ADDRESS : uses\n  ORDER ||--|{ LINE : contains\n  CUSTOMER |o..o| CUSTOMER : refers\n  CUSTOMER {\n    string name PK \"the full name\"\n    string email UK\n    list~string~ tags\n  }\n  ORDER {\n    int id PK\n    string customer FK\n  }\n";

/// The part of an SVG that draws the entity with the given name, up to the next node.
fn entity(svg: &str, name: &str) -> String {
    let start = svg
        .find(&format!("id=\"d-entity-{name}-"))
        .expect("the entity");
    let rest = &svg[start..];
    let end = rest[1..]
        .find("<g class=\"node ")
        .map_or(rest.len(), |end| end + 1);
    rest[..end].to_owned()
}

/// The x of the first text group of the given class in an entity.
fn column_x(entity: &str, class: &str) -> f64 {
    let group = &entity[entity
        .find(&format!(
            "<g class=\"label {class}\" transform=\"translate("
        ))
        .expect("the column")..];
    let rest = &group[group.find('(').unwrap() + 1..];
    rest[..rest.find(',').unwrap()].parse().unwrap()
}

#[test]
fn an_er_diagram_draws_entities_and_markers() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(ENTITIES, &default(None)).unwrap();
    assert!(svg.contains("class=\"erDiagram\""));
    // Every entity is neutral: no role and no palette slot.
    assert!(!svg.contains("data-role="));
    assert!(!svg.contains("data-color-id"));
    // The default's markers under the reference's ids, and the soft shadow.
    for id in [
        "d_er-onlyOneStart",
        "d_er-zeroOrOneEnd",
        "d_er-oneOrMoreEnd",
        "d_er-zeroOrMoreEnd",
    ] {
        assert!(svg.contains(&format!("<marker id=\"{id}\"")), "{id}");
    }
    assert!(svg.contains("class=\"er-line\""));
    assert!(svg.contains("class=\"er-ring\""));
    assert!(svg.contains("stdDeviation=\"1.5\""));
    // The box: round corners, a tinted header and a single rule below it; an entity without attributes is its name alone.
    let customer = entity(&svg, "CUSTOMER");
    assert!(customer.contains("rx=\"13\""));
    assert!(customer.contains("class=\"entity-header\""));
    assert_eq!(customer.matches("<line class=\"divider\"").count(), 1);
    assert_eq!(customer.matches("<line class=\"row-divider\"").count(), 0);
    let line = entity(&svg, "LINE");
    assert!(!line.contains("<line "));
    let sheet = style_sheet(&svg);
    for rule in [
        "#d .edge-thickness-normal,#d .relationshipLine{stroke-width:1.5px;}",
        "#d .node line.divider{stroke:var(--entityDivider);stroke-width:1px;}",
        "#d .attribute-type text,#d .attribute-comment text{fill:var(--titleColor);}",
        "#d .marker.er .er-ring{fill:var(--background);",
        "--background:#FFFFFF;",
    ] {
        assert!(sheet.contains(rule), "{rule}");
    }
}

#[test]
fn an_attribute_row_has_its_name_type_keys_and_comment_in_columns() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(ENTITIES, &default(None)).unwrap();
    let customer = entity(&svg, "CUSTOMER");
    let name = column_x(&customer, "attribute-name");
    let kind = column_x(&customer, "attribute-type");
    let keys = column_x(&customer, "key-text");
    let comment = column_x(&customer, "attribute-comment");
    assert!(name < kind && kind < keys && keys < comment);
    // The columns start on one line in every row.
    assert_eq!(
        customer
            .matches(&format!(
                "<g class=\"label attribute-type\" transform=\"translate({kind}, "
            ))
            .count(),
        3
    );
    // A generic type shows its angle brackets; the keys are as written.
    assert!(customer.contains(">list&lt;string&gt;</tspan>"));
    assert!(customer.contains(">PK</tspan>"));
    assert!(customer.contains("key-badge key-uk"));
    assert!(customer.contains("key-badge key-pk"));
    // A column that no attribute fills takes no room.
    assert!(!entity(&svg, "ORDER").contains("attribute-comment"));
}

#[test]
fn a_composite_key_keeps_both_badges_and_a_straight_relation_keeps_its_line() {
    let source = "erDiagram\n direction LR\n ORDER ||--|{ LINE : contains\n LINE {\n int order_id PK, FK\n int number PK\n }\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(source, &default(None))
        .unwrap();
    let line = entity(&svg, "LINE");
    assert_eq!(line.matches("key-badge key-pk").count(), 2);
    assert_eq!(line.matches("key-badge key-fk").count(), 1);
    let id = "id_entity-ORDER-0_entity-LINE-1_0";
    let points = route(&svg, id);
    let label = label_middle(&svg, id);
    assert!(label.1 + 10.0 < points[0].1, "{label:?} {points:?}");
}

#[test]
fn an_entity_box_measures_its_styled_font_size() {
    let renderer = Renderer::new(&Value::empty_object());
    let diagram = "erDiagram\n  CUSTOMER {\n    string name\n  }\n";
    for (style, width) in [
        ("", "150"),
        ("  style CUSTOMER font-size:24px\n", "199.609375"),
        (
            "  classDef large font-size:24px\n  class CUSTOMER large\n",
            "199.609375",
        ),
    ] {
        let svg = renderer
            .render_with(&format!("{diagram}{style}"), &default(None))
            .unwrap();
        let customer = entity(&svg, "CUSTOMER");
        assert_eq!(attribute_of_class(&customer, "outline", "width"), [width]);
    }
}

#[test]
fn a_relation_is_dashed_unless_identifying_and_its_markers_stand_on_straight_ends() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(ENTITIES, &default(None)).unwrap();
    assert!(
        style_sheet(&svg).contains("#d .edge-pattern-dashed{stroke-dasharray:5 4 !important;}")
    );
    for id in [
        "id_entity-CUSTOMER-0_entity-ORDER-1_0",
        "id_entity-CUSTOMER-0_entity-ADDRESS-2_1",
        "id_entity-ORDER-1_entity-LINE-3_2",
    ] {
        let points = route(&svg, id);
        let length = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
        let (first, last) = (
            length(points[0], points[1]),
            length(points[points.len() - 2], points[points.len() - 1]),
        );
        // A crow's foot with its ring is 24 long; the turn after it takes the corner's radius.
        assert!(first >= 34.0 && last >= 34.0, "{id}: {first} {last}");
    }
    // The relation of an entity to itself stands beside it.
    let refers = route(&svg, "id_entity-CUSTOMER-0_entity-CUSTOMER-0_3");
    assert_eq!(refers.len(), 4, "{refers:?}");
}

#[test]
fn the_er_diagrams_dark_set_and_user_styles_apply() {
    let renderer = Renderer::new(&Value::empty_object());
    let dark = renderer
        .render_with(ENTITIES, &default(Some(ColorScheme::Dark)))
        .unwrap();
    let sheet = style_sheet(&dark);
    assert!(sheet.contains("--mainBkg:#242831;"));
    assert!(sheet.contains("--background:#12141A;"));
    let auto = renderer
        .render_with(ENTITIES, &default(Some(ColorScheme::Auto)))
        .unwrap();
    assert!(style_sheet(&auto).contains("--background:light-dark(#FFFFFF,#12141A);"));
    // The user's variables win, and an entity's own style is written on its outline.
    let config = Value::from(serde_json::json!({
        "themeVariables": { "lineColor": "#ff0000" }
    }));
    let styled = format!("{ENTITIES}  style ORDER fill:#f96,stroke:#333\n");
    let svg = Renderer::new(&config)
        .render_with(&styled, &default(None))
        .unwrap();
    assert!(style_sheet(&svg).contains("--lineColor:#ff0000;"));
    assert!(entity(&svg, "ORDER").contains("class=\"outline\""));
    assert!(entity(&svg, "ORDER").contains("fill:#f96 !important"));
}

/// The series palette of the light set and of the dark set (`ferrigura_render::style`).
const SERIES_LIGHT: [&str; 8] = [
    "#0969C3", "#0F8466", "#9C6310", "#7A55C7", "#4A812B", "#C2456B", "#007B8B", "#B0573A",
];
const SERIES_DARK: [&str; 8] = [
    "#66B4FF", "#4DB89A", "#D9A04A", "#A88DE8", "#8CBF66", "#E98BA6", "#4FC4D1", "#E09A7A",
];
const TINT_LIGHT: [&str; 4] = ["#DFEFFF", "#E2F0ED", "#F3ECE2", "#EFEBF8"];

const PIE: &str = "pie title Pets\n  \"Dogs\" : 386\n  \"Cats\" : 85\n  \"Rats\" : 15\n";
const XY: &str = "xychart\n  title \"Sales\"\n  x-axis [jan, feb, mar]\n  y-axis \"Revenue\" 0 --> 100\n  bar [30, 60, 90]\n  line [20, 50, 80]\n";
const QUADRANT: &str = "quadrantChart\n  title Reach\n  x-axis Low --> High\n  y-axis Low --> High\n  quadrant-1 Expand\n  quadrant-2 Promote\n  quadrant-3 Re-evaluate\n  quadrant-4 Improve\n  A: [0.3, 0.6]\n  B: [0.7, 0.2]\n";
const GANTT: &str = "gantt\n  dateFormat YYYY-MM-DD\n  title Plan\n  section Build\n  Parser :a1, 2024-01-01, 3d\n  Tests :active, a2, after a1, 2d\n  section Ship\n  Release :crit, b1, after a2, 2d\n  Notes :b2, after a2, 1d\n  Old :done, b3, 2024-01-01, 1d\n";
const MINDMAP: &str =
    "mindmap\n  root((Plan))\n    Research\n      Papers\n    Build\n      Parser\n";

/// Renders a text with the given configuration and color scheme.
fn render_default(text: &str, config: &Value, scheme: Option<ColorScheme>) -> String {
    Renderer::new(config)
        .render_with(text, &default(scheme))
        .expect("default")
}

/// The values of an attribute on the elements whose class starts with `class`.
fn attribute_of_class<'a>(svg: &'a str, class: &str, name: &str) -> Vec<&'a str> {
    let marker = format!("class=\"{class}");
    svg.match_indices(&marker)
        .filter_map(|(at, _)| {
            let start = svg[..at].rfind('<')?;
            let end = at + svg[at..].find('>')?;
            attribute_values(&svg[start..end], name).first().copied()
        })
        .collect()
}

#[test]
fn the_charts_and_the_mindmap_draw() {
    for text in [PIE, XY, QUADRANT, GANTT, MINDMAP] {
        let svg = render_default(text, &Value::empty_object(), None);
        assert!(svg.starts_with("<svg "), "{text}");
    }
}

#[test]
fn the_default_charts_distinguish_marks_without_changing_their_values() {
    for scheme in [None, Some(ColorScheme::Dark)] {
        let config = Value::empty_object();
        let xy = render_default(XY, &config, scheme);
        assert!(xy.contains("class=\"chart-grid\""));
        assert!(xy.contains("class=\"line-points\""));
        let quad = render_default(QUADRANT, &config, scheme);
        assert_eq!(attribute_values(&quad, "cx").len(), 4);
        assert_eq!(attribute_values(&quad, "cy").len(), 4);
        let gantt = render_default(GANTT, &config, scheme);
        assert!(gantt.contains(" lane-label\""));
        assert!(gantt.contains("class=\"duration\""));
    }
}

#[test]
fn only_a_single_unambiguous_line_gets_automatic_values() {
    let source =
        "xychart-beta\n x-axis [A,B,C]\n y-axis 0 --> 100\n bar [20,40,60]\n line [20,40,60]\n";
    let renderer = Renderer::new(&Value::empty_object());
    let render = |text: &str| renderer.render_with(text, &default(None)).unwrap();
    let svg = render(source);
    assert_eq!(svg.matches("class=\"point-value\"").count(), 3);
    let different = render(&source.replace("line [20", "line [30"));
    assert!(!different.contains("point-value"));
    let multiple = render(&format!("{source} line [70,30,50]\n"));
    assert_eq!(multiple.matches("class=\"line-points\"").count(), 2);
    assert!(!multiple.contains("point-value"));
}

#[test]
fn gantt_lanes_leave_room_for_long_names_and_compact_rows_keep_inline_labels() {
    let source = "gantt\n dateFormat YYYY-MM-DD\n section Draft\n Prepare the final illustrations for the printed edition :a, 2026-03-02, 5d\n";
    let svg = render_default(source, &Value::empty_object(), None);
    let start = attribute_of_class(&svg, "task task0", "x")[0]
        .parse::<f64>()
        .unwrap();
    assert!(start > 300.0);
    assert!(svg.contains(">5d</text>"));
    let compact = Value::from(serde_json::json!({"gantt":{"displayMode":"compact"}}));
    assert!(!render_default(source, &compact, None).contains(" lane-label\""));
}

#[test]
fn a_pies_slices_take_the_series_palette_in_order() {
    let svg = render_default(PIE, &Value::empty_object(), None);
    assert_eq!(
        attribute_of_class(&svg, "pieCircle", "fill"),
        &SERIES_LIGHT[..3]
    );
    let sheet = style_sheet(&svg);
    assert!(sheet.contains("opacity: 1;"), "{sheet}");
    assert!(sheet.contains("--pieStrokeColor: #FFFFFF;"), "{sheet}");
    let svg = render_default(PIE, &Value::empty_object(), Some(ColorScheme::Dark));
    assert_eq!(
        attribute_of_class(&svg, "pieCircle", "fill"),
        &SERIES_DARK[..3]
    );
    // Both schemes: the light colors as attributes, the pairs in the sheet.
    let svg = render_default(PIE, &Value::empty_object(), Some(ColorScheme::Auto));
    assert!(style_sheet(&svg).contains(&format!(
        "--pie1:light-dark({},{});",
        SERIES_LIGHT[0], SERIES_DARK[0]
    )));
}

#[test]
fn a_users_slice_color_wins_in_a_pie() {
    let config = Value::from(serde_json::json!({"themeVariables": {"pie2": "#ff0000"}}));
    let svg = render_default(PIE, &config, None);
    assert_eq!(
        attribute_of_class(&svg, "pieCircle", "fill"),
        [SERIES_LIGHT[0], "#ff0000", SERIES_LIGHT[2]]
    );
}

#[test]
fn an_xy_charts_plots_take_the_series_palette() {
    let svg = render_default(XY, &Value::empty_object(), None);
    assert!(
        svg.contains(&format!("fill=\"{}\"", SERIES_LIGHT[0])),
        "the bars"
    );
    assert!(
        svg.contains(&format!("stroke=\"{}\"", SERIES_LIGHT[1])),
        "the line"
    );
    let svg = render_default(XY, &Value::empty_object(), Some(ColorScheme::Dark));
    assert!(
        svg.contains(&format!("fill=\"{}\"", SERIES_DARK[0])),
        "the dark bars"
    );
}

#[test]
fn an_xy_chart_reads_its_orientation_from_the_site() {
    let site = Value::from(serde_json::json!({"xyChart": {"chartOrientation": "horizontal"}}));
    let horizontal = XY.replacen("xychart", "xychart horizontal", 1);
    let vertical = XY.replacen("xychart", "xychart vertical", 1);
    let from_diagram =
        format!("---\nconfig: {{ xyChart: {{ chartOrientation: vertical }} }}\n---\n{XY}");
    let empty = Value::empty_object();
    assert_eq!(
        render_default(XY, &site, None),
        render_default(&horizontal, &empty, None)
    );
    let expected_vertical = render_default(XY, &empty, None);
    assert_ne!(render_default(XY, &site, None), expected_vertical);
    assert_eq!(render_default(&vertical, &site, None), expected_vertical);
    assert_eq!(
        render_default(&from_diagram, &site, None),
        expected_vertical
    );
}

#[test]
fn a_users_palette_and_xy_colors_win_in_an_xy_chart() {
    let text = format!(
        "---\nconfig:\n  themeVariables:\n    xyChart:\n      plotColorPalette: \"#111111, #222222\"\n---\n{XY}"
    );
    let palette = Value::from(serde_json::json!({
        "themeVariables": {"xyChart": {"plotColorPalette": "#334455,#556677"}}
    }));
    let svg = render_default(XY, &palette, None);
    assert!(svg.contains("fill=\"#334455\""), "the site's bar color");
    assert!(svg.contains("stroke=\"#556677\""), "the site's line color");
    let svg = render_default(&text, &palette, None);
    assert!(svg.contains("fill=\"#111111\""), "the text's bar color");
    assert!(svg.contains("stroke=\"#222222\""), "the text's line color");
    let protected = Value::from(serde_json::json!({
        "secure": ["themeVariables"],
        "themeVariables": {"xyChart": {"plotColorPalette": "#334455,#556677"}}
    }));
    assert_eq!(
        render_default(&text, &protected, None),
        render_default(XY, &palette, None)
    );
    // A site's title color keeps the default's palette: the group is merged key by key.
    let config =
        Value::from(serde_json::json!({"themeVariables": {"xyChart": {"titleColor": "#123456"}}}));
    let svg = render_default(XY, &config, None);
    assert!(svg.contains("fill=\"#123456\""), "the site's title color");
    assert!(
        svg.contains(&format!("fill=\"{}\"", SERIES_LIGHT[0])),
        "the default's palette"
    );
}

#[test]
fn a_quadrant_charts_quadrants_are_tints_of_the_palette() {
    let svg = render_default(QUADRANT, &Value::empty_object(), None);
    for tint in TINT_LIGHT {
        assert!(svg.contains(&format!("fill=\"{tint}\"")), "{tint}");
    }
    assert!(
        svg.contains(&format!("fill=\"{}\"", SERIES_LIGHT[0])),
        "the points"
    );
    let config = Value::from(serde_json::json!({"themeVariables": {"quadrant1Fill": "#abcdef"}}));
    let svg = render_default(QUADRANT, &config, None);
    assert!(
        svg.contains("fill=\"#abcdef\""),
        "the user's quadrant color"
    );
}

#[test]
fn a_gantt_sections_bars_take_its_series_color() {
    let svg = render_default(GANTT, &Value::empty_object(), None);
    let task = |section: usize| attribute_of_class(&svg, &format!("task task{section}"), "fill");
    assert_eq!(task(0), [TINT_LIGHT[0]]);
    assert_eq!(task(1), [TINT_LIGHT[1]]);
    assert_eq!(
        attribute_of_class(&svg, "task task1", "stroke"),
        [SERIES_LIGHT[1]]
    );
    // A critical task is red and a done one neutral, whatever their section.
    assert_eq!(
        attribute_of_class(&svg, "task crit1", "stroke"),
        ["#C93C37"]
    );
    assert_eq!(attribute_of_class(&svg, "task done1", "fill"), ["#EEF0F3"]);
    let sheet = style_sheet(&svg);
    assert!(
        sheet.contains(".task1, #d .active1{fill: var(--seriesTint1); stroke: var(--series1)}")
    );
    assert!(sheet.contains(".task{stroke-width: 1.25px}"));
    // Both schemes carry the dark series as the second value.
    let svg = render_default(GANTT, &Value::empty_object(), Some(ColorScheme::Auto));
    assert!(style_sheet(&svg).contains(&format!(
        "--series1:light-dark({},{});",
        SERIES_LIGHT[1], SERIES_DARK[1]
    )));
}

#[test]
fn a_users_task_color_colors_every_gantt_bar() {
    let config = Value::from(serde_json::json!({"themeVariables": {"taskBkgColor": "#abcdef"}}));
    let svg = render_default(GANTT, &config, None);
    assert_eq!(attribute_of_class(&svg, "task task0", "fill"), ["#abcdef"]);
    assert_eq!(attribute_of_class(&svg, "task task1", "fill"), ["#abcdef"]);
    assert!(!style_sheet(&svg).contains("var(--seriesTint1)"));
}

#[test]
fn a_mindmaps_branches_share_a_hue_with_their_connectors() {
    let svg = render_default(MINDMAP_TREE, &Value::empty_object(), None);
    let sheet = style_sheet(&svg);
    assert!(sheet.contains(".section-0 polygon{fill:#d5f7e7;stroke:#0b8862;"));
    assert!(sheet.contains(".section-edge-0.mindmap-stem{fill:#0b8862;stroke:none;}"));
    assert!(sheet.contains(".section-edge-1{stroke:#99680a;}"));
    assert!(sheet.contains(".section-root polygon{fill:#1b2944;stroke:#1b2944;}"));
    assert!(sheet.contains(".studio-leaf rect{fill:none;stroke:none;}"));
    assert_eq!(svg.matches(" mindmap-stem\"").count(), 4);
    assert_eq!(svg.matches(" mindmap-connector\"").count(), 3);
    assert_eq!(svg.matches(" studio-leaf\"").count(), 3);
    let config = Value::from(
        serde_json::json!({"themeVariables":{"cScale1":"#abcdef","cScalePeer1":"#133456","cScaleLabel1":"#123456"}}),
    );
    let svg = render_default(MINDMAP, &config, None);
    let sheet = style_sheet(&svg);
    assert!(sheet.contains(".section-0 polygon{fill:#abcdef;stroke:#133456;"));
    assert!(sheet.contains(".section-0.studio-leaf text{fill:#123456;}"));
}

#[test]
fn mindmap_sections_follow_the_tree_without_repeating_after_eleven() {
    let renderer = Renderer::new(&Value::empty_object());
    let source = "mindmap\n  Plan\n    A\n    B\n    C\n    D\n    E\n    F\n    G\n    H\n    I\n    J\n    K\n    L";
    let svg = renderer.render_with(source, &default(None)).unwrap();
    assert!(svg.contains(" section-edge-11 "));
    let depth = "---\nconfig:\n  mindmap:\n    colorBy: depth\n---\nmindmap\n  Plan\n      A\n          b[Explicit]\n      C\n          Leaf";
    let svg = renderer.render_with(depth, &default(None)).unwrap();
    assert_eq!(svg.matches(" section-edge-1 ").count(), 2);
    assert_eq!(svg.matches(" studio-leaf\"").count(), 1);
    assert!(!style_sheet(&svg).contains(".section-edge-2{"));
}

#[test]
fn a_mindmap_root_shares_the_terminal_accent() {
    let scheme = Some(ColorScheme::Auto);
    let config = Value::from(serde_json::json!({ "themeVariables": { "accentColor": "#ddd" } }));
    let svg = render_default(MINDMAP, &config, scheme);
    let sheet = style_sheet(&svg);
    assert!(sheet.contains(
        "#d .section-root polygon{fill:light-dark(#0969C3,#ddd);stroke:light-dark(#0969C3,#ddd);}"
    ));
    assert!(sheet.contains("#d .section-root text{fill:light-dark(#FFFFFF,#12141A);}"));
    assert!(sheet.contains("#d .section-edge-0{stroke:light-dark(#0b8862,#08b785);}"));

    let renderer = Renderer::new(&config);
    for (variable, value, fill, text) in [
        ("git0", "#734596", "#734596", "#12141A"),
        ("gitBranchLabel0", "#332044", "#ddd", "#332044"),
    ] {
        let diagram =
            format!("---\nconfig:\n  themeVariables:\n    {variable}: '{value}'\n---\n{MINDMAP}");
        let svg = renderer
            .render_with(&diagram, &default(Some(ColorScheme::Dark)))
            .unwrap();
        let sheet = style_sheet(&svg);
        assert!(sheet.contains(&format!(
            "#d .section-root polygon{{fill:{fill};stroke:{fill};}}"
        )));
        assert!(sheet.contains(&format!("#d .section-root text{{fill:{text};}}")));
    }
}

/// A mindmap whose root has four branches, the first with three leaves.
const MINDMAP_TREE: &str = "mindmap\n  root\n    North\n      one\n      two\n      three\n    East\n    South\n    West\n";

/// The center of the mindmap node with the given number, from its group's `translate`.
fn mindmap_center(svg: &str, number: usize) -> (f64, f64) {
    let group = &svg[svg
        .find(&format!("id=\"d-node_{number}\""))
        .expect("the node")..];
    let transform = attribute_values(group, "transform")[0];
    let inner = transform
        .strip_prefix("translate(")
        .and_then(|rest| rest.strip_suffix(')'))
        .expect("a translate");
    let (x, y) = inner.split_once(',').expect("two numbers");
    (x.trim().parse().unwrap(), y.trim().parse().unwrap())
}

/// The size of the outline of the mindmap node with the given number.
fn mindmap_size(svg: &str, number: usize) -> (f64, f64) {
    let group = &svg[svg
        .find(&format!("id=\"d-node_{number}\""))
        .expect("the node")..];
    let rect = &group[group
        .find("<rect class=\"basic label-container\"")
        .expect("its rect")..];
    let rect = &rect[..rect.find("/>").expect("the rect's end")];
    let number = |name: &str| -> f64 { attribute_values(rect, name)[0].parse().unwrap() };
    (number("width"), number("height"))
}

#[test]
fn a_mindmap_runs_clockwise_around_its_root() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(MINDMAP_TREE, &default(None)).unwrap();
    // Nodes in pre-order: 0 root, 1 North, 2-4 its leaves, 5 East, 6 South, 7 West.
    let root = mindmap_center(&svg, 0);
    let [north, east, south, west] = [1, 5, 6, 7].map(|n| mindmap_center(&svg, n));
    // Two branches per side, clockwise from the top right.
    assert!(north.0 > root.0 && east.0 > root.0 && north.1 < east.1);
    assert!(south.0 < root.0 && west.0 < root.0 && south.1 > west.1);
    let inner = |n: usize, center: (f64, f64)| center.0 + mindmap_size(&svg, n).0 / 2.0;
    assert_eq!(inner(6, south), inner(7, west));
    // The same text gives the same drawing.
    assert_eq!(
        svg,
        renderer.render_with(MINDMAP_TREE, &default(None)).unwrap()
    );
}

#[test]
fn a_mindmap_node_stands_between_its_children_with_even_room() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(MINDMAP_TREE, &default(None)).unwrap();
    let north = mindmap_center(&svg, 1);
    let leaves = [2, 3, 4].map(|n| (mindmap_center(&svg, n), mindmap_size(&svg, n)));
    // In the order of the text, from top to bottom, beyond their parent.
    assert!(leaves[0].0.1 < leaves[1].0.1 && leaves[1].0.1 < leaves[2].0.1);
    for (center, _) in &leaves {
        assert!(center.0 > north.0);
    }
    assert_eq!(north.1, f64::midpoint(leaves[0].0.1, leaves[2].0.1));
    // The same room between each two siblings.
    let gap = |a: &((f64, f64), (f64, f64)), b: &((f64, f64), (f64, f64))| {
        (b.0.1 - b.1.1 / 2.0) - (a.0.1 + a.1.1 / 2.0)
    };
    let first = gap(&leaves[0], &leaves[1]);
    assert!((first - gap(&leaves[1], &leaves[2])).abs() < 1e-9);
    assert_eq!(leaves[1].0.1 - leaves[0].0.1, 44.);
}

#[test]
fn a_mindmap_line_meets_its_nodes_level() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(MINDMAP_TREE, &default(None)).unwrap();
    let north = mindmap_center(&svg, 1);
    let (north_width, _) = mindmap_size(&svg, 1);
    let one = mindmap_center(&svg, 2);
    let (one_width, _) = mindmap_size(&svg, 2);
    let points = route(&svg, "edge_1_2");
    let (first, last) = (points[0], points[points.len() - 1]);
    // From just inside the parent's outer side to the middle of the child's inner side, level at
    // both ends.
    assert_eq!(first, (north.0 + north_width / 2.0 - 4.0, north.1));
    assert_eq!(last, (one.0 - one_width / 2.0, one.1));
    assert_eq!(points[1].1, first.1);
    assert_eq!(points[points.len() - 2].1, last.1);
    // A branch's line starts inside the root near its side and runs level into the branch.
    let root = mindmap_center(&svg, 0);
    let branch = route(&svg, "edge_0_5");
    assert_eq!(branch[0].0, root.0 + mindmap_size(&svg, 0).0 / 2.0 - 10.0);
    assert!(branch[0].1 > root.1);
    assert_eq!(branch[branch.len() - 2].1, branch[branch.len() - 1].1);
}

#[test]
fn a_mindmap_node_is_smaller_the_further_it_stands_from_the_root() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer
        .render_with("mindmap\n  Word\n    Word\n      Word\n", &default(None))
        .unwrap();
    let [root, branch, leaf] = [0, 1, 2].map(|n| mindmap_size(&svg, n));
    assert!(
        root.0 > branch.0 && branch.0 > leaf.0,
        "{root:?} {branch:?} {leaf:?}"
    );
    assert!(
        root.1 > branch.1 && branch.1 > leaf.1,
        "{root:?} {branch:?} {leaf:?}"
    );
}

#[test]
fn a_mindmap_keeps_a_layout_its_configuration_names() {
    let renderer = Renderer::new(&Value::empty_object());
    let text = "---\nconfig:\n  layout: tidy-tree\n---\nmindmap\n  root\n    a\n    b\n    c\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    // The tidy tree alternates the branches between the sides, the first one on the left. The
    // mode's own layout would put the first two on the right.
    let root = mindmap_center(&svg, 0);
    assert!(mindmap_center(&svg, 1).0 < root.0);
    assert!(mindmap_center(&svg, 2).0 > root.0);
    let elk = "---\nconfig:\n  layout: elk\n---\nmindmap\n  root\n    a\n    b\n";
    assert!(renderer.render_with(elk, &default(None)).is_ok());
}

#[test]
fn a_label_adds_its_extent_to_one_gap_between_steps() {
    use ferrigura::probes::with_flowchart_probe;
    use ferrigura_render::flowchart::pilot;

    for direction in ["LR", "RL", "TB", "BT"] {
        let source = format!("flowchart {direction}\n A --> B -->|Yes| C -->|Approved| D");
        let config = Value::empty_object();
        let options = RenderOptions::default();
        let graph =
            with_flowchart_probe(&source, &config, &options, pilot::measured_graph).unwrap();
        let layout = with_flowchart_probe(&source, &config, &options, pilot::elk_geometry).unwrap();
        let (axis, dimension) = match direction {
            "LR" | "RL" => ("x", "labelWidth"),
            _ => ("y", "labelHeight"),
        };
        let span = |i: usize| {
            let points = layout["edges"][i]["points"].as_array().unwrap();
            let start = points[0][axis].as_f64().unwrap();
            let end = points.last().unwrap()[axis].as_f64().unwrap();
            (end - start).abs()
        };
        for i in [1, 2] {
            let extent = graph["edges"][i][dimension].as_f64().unwrap();
            assert!(
                (span(i) - span(0) - extent).abs() < 0.01,
                "{direction}: {layout}"
            );
        }
    }
}

#[test]
fn siblings_stand_in_one_layer_whether_or_not_their_edges_carry_labels() {
    let renderer = Renderer::new(&Value::empty_object());
    // ELK gives a label a layer of its own: the part whose relation carries a label stood a layer
    // below the other.
    let cars = "classDiagram\n  Car \"1\" *-- \"4\" Wheel\n  Car \"1\" *-- \"1\" Engine : has\n";
    let svg = renderer.render_with(cars, &default(None)).unwrap();
    let (wheel, engine) = (class_middle(&svg, "Wheel"), class_middle(&svg, "Engine"));
    assert!((wheel.1 - engine.1).abs() < 1e-6, "{wheel:?} {engine:?}");
    assert!(class_middle(&svg, "Car").1 < wheel.1);

    // The children of a node, and the parents of a node alike.
    let children = "flowchart TD\n  A[Order] --> B[Pack]\n  A -->|paid| C[Ship]\n";
    let parents = "flowchart TD\n  A[Order] --> C[Ship]\n  B[Refund] -->|approved| C\n";
    for (text, one, other) in [(children, "B", "C"), (parents, "A", "B")] {
        let svg = renderer.render_with(text, &default(None)).unwrap();
        let (one, other) = (node_middle(&svg, one), node_middle(&svg, other));
        assert!((one.1 - other.1).abs() < 1e-6, "{text}: {one:?} {other:?}");
    }

    // A child that leads to the other is no sibling: it stays in the layer after its parent.
    let chain = "flowchart TD\n  A[Order] -->|paid| B[Ship]\n  A --> C[Pack]\n  C --> B\n";
    let svg = renderer.render_with(chain, &default(None)).unwrap();
    let unlabeled = renderer
        .render_with(&chain.replace("|paid| ", ""), &default(None))
        .unwrap();
    let gap = |svg: &str| node_middle(svg, "C").1 - node_middle(svg, "A").1;
    assert!((gap(&svg) - gap(&unlabeled)).abs() < 1e-6);
    assert!(node_middle(&svg, "C").1 < node_middle(&svg, "B").1);
}

/// A sequence diagram with an actor, a database, a participant, an activation, a note and the
/// frames `alt` and `loop`.
const SEQUENCE: &str = "sequenceDiagram\n  actor User\n  participant Web\n  participant Store@{ \"type\": \"database\" }\n  User->>+Web: Sign in\n  Web->>Store: Find user\n  Store-->>Web: User\n  Note right of Store: Hashed\n  alt Valid password\n    Web-->>User: Welcome\n  else Wrong password\n    Web--xUser: Denied\n  end\n  loop Every minute\n    Web->>Web: Refresh\n  end\n  deactivate Web\n";

#[test]
fn a_sequence_diagram_draws() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(SEQUENCE, &default(None)).unwrap();
    for role in ["actor", "data", "decision"] {
        assert!(svg.contains(&format!("data-role=\"{role}\"")), "{role}");
    }
    // The frame of `loop` stays neutral.
    let drawing = &svg[svg.find("</style>").unwrap()..];
    assert_eq!(drawing.matches("data-role=\"decision\"").count(), 1);
    // The default's own arrowhead, round participant boxes and one rounded outline per frame.
    assert!(svg.contains("M 0 0 L 8 4 L 0 8 L 1.6 4 z"));
    assert!(!svg.contains("<symbol "));
    assert!(svg.contains("class=\"actor actor-top"));
    assert!(svg.contains(" rx=\"8\""));
    assert!(svg.contains("<rect x=") && svg.contains("class=\"loopLine\""));
    // No palette: the colors are the style sheet's, not inline per participant.
    assert!(!svg.contains("style=\"stroke: "));
    assert!(!svg.contains("style=\"fill: #"));
    let sheet = style_sheet(&svg);
    assert!(sheet.contains("--activationBkgColor:#DFEFFF;"));
    assert!(sheet.contains("--decisionBorder:#B7791F;"));
    assert!(sheet.contains("stroke-width:1.25px"));
}

#[test]
fn the_sequence_diagrams_dark_set_and_user_variables_apply() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer
        .render_with(SEQUENCE, &default(Some(ColorScheme::Dark)))
        .unwrap();
    let sheet = style_sheet(&svg);
    assert!(sheet.contains("--actorBkg:#242831;"));
    assert!(sheet.contains("--terminalBorder:#1072CD;"));
    let both = renderer
        .render_with(SEQUENCE, &default(Some(ColorScheme::Auto)))
        .unwrap();
    assert!(style_sheet(&both).contains("light-dark("));

    let config = Value::from(serde_json::json!({
        "themeVariables": { "actorBkg": "#ffeedd", "signalColor": "#ff0000" }
    }));
    let svg = Renderer::new(&config)
        .render_with(SEQUENCE, &default(None))
        .unwrap();
    let sheet = style_sheet(&svg);
    assert!(sheet.contains("--actorBkg:#ffeedd;"));
    assert!(sheet.contains("--signalColor:#ff0000;"));
}

/// The x of every lifeline of a sequence diagram, from the left.
fn lifelines(svg: &str) -> Vec<f64> {
    let mut xs: Vec<f64> = svg
        .split("<line ")
        .skip(1)
        .filter(|line| line.contains("data-et=\"life-line\""))
        .map(|line| {
            attribute_values(&format!(" {line}"), "x1")[0]
                .parse()
                .unwrap()
        })
        .collect();
    xs.sort_by(f64::total_cmp);
    xs
}

/// The width and the height of the header box of the participant `name`.
fn participant_box(svg: &str, name: &str) -> (f64, f64) {
    let rect = svg
        .split("<rect ")
        .map(|rect| &rect[..rect.find('>').unwrap_or(rect.len())])
        .find(|rect| {
            rect.contains(&format!("name=\"{name}\"")) && rect.contains("class=\"actor actor-top")
        })
        .expect("the participant's box");
    let rect = format!(" {rect}");
    (
        attribute_values(&rect, "width")[0].parse().unwrap(),
        attribute_values(&rect, "height")[0].parse().unwrap(),
    )
}

#[test]
fn a_sequences_columns_share_one_pitch_unless_a_label_needs_more() {
    let text = "sequenceDiagram\n  participant A\n  participant B\n  participant C\n  participant D\n  A->>B: hi\n  B->>C: a much longer message between B and C\n  C->>D: ok\n";
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let xs = lifelines(&svg);
    let pitches: Vec<f64> = xs.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert_eq!(pitches[0], 212.0, "{pitches:?}");
    assert_eq!(pitches[2], 212.0, "{pitches:?}");
    assert!(pitches[1] > 212.0, "{pitches:?}");
}

#[test]
fn a_participant_box_fits_its_name_and_the_row_fits_the_boxes() {
    let renderer = Renderer::new(&Value::empty_object());
    let text = "sequenceDiagram\n  participant A\n  participant Authentication\n  A->>Authentication: hi\n";
    let svg = renderer.render_with(text, &default(None)).unwrap();
    let (width, height) = participant_box(&svg, "A");
    assert_eq!(width, 156.0);
    assert_eq!(height, 56.0);
    let (wide, _) = participant_box(&svg, "Authentication");
    assert!(wide > 156.0, "{wide}");
    // Without a glyph, the lifelines start below the boxes, at the height of the row.
    assert!(svg.contains(" y1=\"56\""));
    // With an actor, the row is the glyph's, and the boxes stand on its bottom.
    let svg = renderer.render_with(SEQUENCE, &default(None)).unwrap();
    let (_, height) = participant_box(&svg, "Web");
    assert_eq!(height, 56.0);
}

#[test]
fn a_frames_title_shares_the_border_and_labels_interrupt_the_lifelines() {
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(SEQUENCE, &default(None)).unwrap();
    // The titles have no brackets.
    assert!(!svg.contains(">[") && !svg.contains("]<"));
    assert!(svg.contains("class=\"loopText\""));
    let title = svg
        .split("<text ")
        .find(|text| text.contains("class=\"loopText\""))
        .expect("a title");
    assert!(title.contains("text-anchor=\"start\""));
    // Every lifeline is masked, and the mask has a black box for each label.
    let masked = svg.matches("mask=\"url(#d-label-gaps)\"").count();
    assert_eq!(masked, 3);
    assert!(svg.matches("fill=\"black\"").count() >= 7);
}

#[test]
fn short_sequences_emphasize_the_busiest_participant_and_color_by_line_type() {
    let source = "sequenceDiagram\n participant A\n participant B\n participant C\n B->>A: Left\n A-->>B: Right\n B->>C: Next\n C-->>B: Done";
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(source, &default(None)).unwrap();
    let drawing = svg.as_str();
    assert!(!drawing.contains("actor-bottom"));
    assert_eq!(
        drawing.matches("actor-top seq-participant-primary").count(),
        1
    );
    assert!(drawing.split("<rect ").any(|rect| {
        let tag = rect.split('>').next().unwrap();
        tag.contains("name=\"B\"") && tag.contains("seq-participant-primary")
    }));
    assert_eq!(
        drawing
            .matches("class=\"messageText messageReply\"")
            .count(),
        2
    );
    assert_eq!(
        drawing
            .matches("marker-end=\"url(#d-arrowhead-reply)\"")
            .count(),
        2
    );
    assert!(style_sheet(&svg).contains("--signalReplyColor:#087965;"));
    let longer = format!("{source}\n A->>C: Another");
    assert!(
        renderer
            .render_with(&longer, &default(None))
            .unwrap()
            .contains("actor-bottom")
    );
    let tie = renderer
        .render_with("sequenceDiagram\n A->>B: Ping", &default(None))
        .unwrap();
    assert!(!tie.contains("actor-top seq-participant-primary"));
    assert!(!tie.contains("id=\"d-arrowhead-reply\""));
    let configured = Renderer::new(&Value::from(
        serde_json::json!({"sequence":{"mirrorActors":true,"messageFontWeight":400},"themeVariables":{"signalColor":"#123456"}}),
    ));
    let svg = configured.render_with(source, &default(None)).unwrap();
    assert!(svg.contains("actor-bottom"));
    assert!(svg.contains("font-weight: 400;"));
    assert!(svg.contains("--signalReplyColor:var(--signalColor);"));
    let no_footer = format!("---\nconfig:\n  sequence:\n    mirrorActors: false\n---\n{longer}");
    assert!(
        !configured
            .render_with(&no_footer, &default(None))
            .unwrap()
            .contains("actor-bottom")
    );
}

#[test]
fn notes_share_a_rounded_fill_and_inset_rule_in_all_three_renderers() {
    let renderer = Renderer::new(&Value::from(serde_json::json!({
        "themeVariables": {"noteBkgColor":"#fff0c0","noteBorderColor":"#975003"}
    })));
    for source in [
        NOTES,
        SEQUENCE,
        "classDiagram\nclass Article\nnote for Article \"Editorial review\"\n",
    ] {
        let svg = renderer
            .render_with(source, &default(Some(ColorScheme::Auto)))
            .unwrap();
        let doc = roxmltree::Document::parse(&svg).unwrap();
        let note = doc
            .descendants()
            .find(|node| node.attribute("class") == Some("annotation"))
            .unwrap();
        let parts: Vec<_> = note.children().filter(|n| n.has_tag_name("rect")).collect();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].attribute("rx"), Some("9"));
        assert_eq!(parts[1].attribute("width"), Some("3"));
        assert!(style_sheet(&svg).contains("--noteBkgColor:#fff0c0;"));
        assert!(style_sheet(&svg).contains("--noteBorderColor:#975003;"));
    }
}

#[test]
fn the_widest_section_legend_sets_the_frame_width() {
    let source = "sequenceDiagram\nalt Ready\nA->>A: Go\nelse AReallyLongConditionWithNoPossibleLineBreakAnywhere\nA->>A: Wait\nend\n";
    let renderer = Renderer::new(&Value::empty_object());
    let short = renderer
        .render(&source.replace(
            "AReallyLongConditionWithNoPossibleLineBreakAnywhere",
            "Later",
        ))
        .unwrap();
    let svg = renderer.render(source).unwrap();
    let frame = |svg: &str| {
        let doc = roxmltree::Document::parse(svg).unwrap();
        let rect = doc
            .descendants()
            .find(|node| node.attribute("class") == Some("frame-wash"))
            .unwrap();
        let value = |key| rect.attribute(key).unwrap().parse::<f64>().unwrap();
        (value("x"), value("width"))
    };
    let (left, width) = frame(&svg);
    assert!(width > frame(&short).1);
    let doc = roxmltree::Document::parse(&svg).unwrap();
    let keyword = doc
        .descendants()
        .find(|node| node.has_tag_name("text") && node.text() == Some("else"))
        .unwrap();
    assert_eq!(
        keyword.attribute("x").unwrap().parse::<f64>().unwrap(),
        left + 24.0
    );
    let mut lines = doc
        .descendants()
        .filter(|node| node.attribute("class") == Some("sectionTitle"));
    assert_eq!(keyword.attribute("y"), lines.next().unwrap().attribute("y"));
    assert!(lines.next().is_some());
}

#[test]
fn nested_sequence_tints_are_behind_the_messages_and_legends() {
    let source =
        "sequenceDiagram\npar Read\nA->>B: Get\nand Write\nopt Ready\nB->>A: Save\nend\nend\n";
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(source, &default(None)).unwrap();
    assert!(!svg.contains("class=\"labelBox\""));
    assert!(svg.contains(">and<"));
    assert_eq!(svg.matches("class=\"frame-wash\"").count(), 2);
    assert!(svg.rfind("class=\"frame-wash\"").unwrap() < svg.find("class=\"labelText\"").unwrap());
}

#[test]
fn a_long_legend_fits_between_the_rounded_corners() {
    let source = "flowchart TB\nsubgraph G [Editorial review and publication]\n  A --> B\nend\n";
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer.render_with(source, &default(None)).unwrap();
    let doc = roxmltree::Document::parse(&svg).unwrap();
    let frame = doc
        .descendants()
        .find(|node| node.attribute("id") == Some("d-G"))
        .unwrap()
        .first_element_child()
        .unwrap();
    let dashes: Vec<f64> = frame
        .attribute("stroke-dasharray")
        .unwrap()
        .split_whitespace()
        .map(|x| x.parse().unwrap())
        .collect();
    let width: f64 = frame.attribute("width").unwrap().parse().unwrap();
    assert_eq!(dashes[0], 6.0);
    assert!(dashes[1] > 150.0 && dashes[0] + dashes[1] <= width - 24.0);
}

#[test]
fn an_unavoidable_through_edge_leaves_a_gap_under_the_legend() {
    let source = "flowchart TB\nStart --> A\nsubgraph G [Editorial review and publication]\n  A --> B\nend\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(source, &default(None))
        .unwrap();
    let doc = roxmltree::Document::parse(&svg).unwrap();
    let frame = doc
        .descendants()
        .find(|node| node.attribute("id") == Some("d-G"))
        .unwrap()
        .first_element_child()
        .unwrap();
    assert!(frame.has_attribute("stroke-dasharray"));
    let mask = doc
        .descendants()
        .find(|node| node.attribute("id") == Some("d-label-gaps"))
        .unwrap();
    let hole = mask
        .descendants()
        .find(|node| node.attribute("fill") == Some("black"))
        .unwrap();
    let value = |node: roxmltree::Node<'_, '_>, key: &str| {
        node.attribute(key).unwrap().parse::<f64>().unwrap()
    };
    assert_eq!(
        value(hole, "y") + value(hole, "height") / 2.0,
        value(frame, "y")
    );
}

#[test]
fn a_legend_moves_inside_when_the_arrow_ends_at_its_title() {
    let source = "flowchart TB\nStart --> G\nsubgraph G [Editorial review and publication]\n  A --> B\nend\n";
    let svg = Renderer::new(&Value::empty_object())
        .render_with(source, &default(None))
        .unwrap();
    let doc = roxmltree::Document::parse(&svg).unwrap();
    let frame = doc
        .descendants()
        .find(|node| node.attribute("id") == Some("d-G"))
        .unwrap()
        .first_element_child()
        .unwrap();
    assert!(!frame.has_attribute("stroke-dasharray"));
    assert!(!svg.contains("<mask id=\"d-label-gaps\""));
}

/// The `style` of each element with the given class, in document order.
fn styles_of_class<'a>(svg: &'a str, class: &str) -> Vec<&'a str> {
    let pattern = format!("class=\"{class}\"");
    svg.match_indices('<')
        .filter_map(|(at, _)| {
            let tag = &svg[at..at + svg[at..].find('>')?];
            tag.contains(&pattern)
                .then(|| attribute_values(tag, "style").first().copied())
                .flatten()
        })
        .collect()
}

#[test]
fn body_text_is_regular_and_only_titles_are_bold() {
    let renderer = Renderer::new(&Value::empty_object());
    // Process boxes, terminals and decisions: every run is regular, and the bold face is not
    // embedded.
    let flow = "flowchart TD\n  A([Start]) --> B[Write the guide]\n  B --> C{Approved?}\n  C -- yes --> D([Done])\n";
    let svg = renderer.render_with(flow, &default(None)).unwrap();
    let weights = attribute_values(nodes(&svg), "font-weight");
    assert!(!weights.is_empty());
    assert!(
        weights.iter().all(|weight| *weight == "normal"),
        "{weights:?}"
    );
    assert!(!style_sheet(&svg).contains("font-weight:300 700"));
    // Markdown bold still takes the bold face.
    let svg = renderer
        .render_with("flowchart TD\n  A[\"`**Bold** step`\"]\n", &default(None))
        .unwrap();
    assert!(attribute_values(nodes(&svg), "font-weight").contains(&"bold"));
    assert!(style_sheet(&svg).contains("font-weight:300 700"));

    // A sequence's names and messages are regular; a frame's keyword titles the frame.
    let sequence = "sequenceDiagram\n  App->>API: Load profile\n  alt Cache hit\n    API-->>App: Profile\n  else Cache miss\n    API->>App: Fetch\n  end\n";
    let svg = renderer.render_with(sequence, &default(None)).unwrap();
    let names = styles_of_class(&svg, "actor actor-box");
    assert!(!names.is_empty());
    assert!(
        names
            .iter()
            .all(|style| style.contains("font-weight: 400;")),
        "{names:?}"
    );
    let messages = styles_of_class(&svg, "messageText");
    assert!(!messages.is_empty());
    assert!(
        messages
            .iter()
            .all(|style| style.contains("font-weight: 400;")),
        "{messages:?}"
    );
    // A frame's keyword is regular too, and the bold face is not embedded.
    let keywords = styles_of_class(&svg, "labelText");
    assert_eq!(keywords.len(), 2, "alt and else");
    assert!(
        keywords
            .iter()
            .all(|style| style.contains("font-weight: 400;")),
        "{keywords:?}"
    );
    // An explicit message weight still sets the keyword's.
    let config = Value::from(serde_json::json!({"sequence": {"messageFontWeight": 700}}));
    let bold = Renderer::new(&config)
        .render_with(sequence, &default(None))
        .unwrap();
    assert!(
        styles_of_class(&bold, "labelText")
            .iter()
            .all(|style| style.contains("font-weight: 700;"))
    );

    // Card names and a mindmap's root use the heavier face. Fields and key badges stay regular.
    let class = "classDiagram\n  class Exporter {\n    +run()\n  }\n";
    let class = renderer.render_with(class, &default(None)).unwrap();
    assert!(attribute_values(&class, "font-weight").contains(&"600"));
    let mindmap = "mindmap\n  Release\n    Code\n      Tests\n    Docs\n";
    let mindmap = renderer.render_with(mindmap, &default(None)).unwrap();
    assert_eq!(
        attribute_values(&mindmap, "font-weight")
            .iter()
            .filter(|weight| **weight == "bold")
            .count(),
        1,
        "the root alone"
    );
    let er = "erDiagram\n  USER {\n    int id PK\n    int team FK\n  }\n";
    let er = renderer.render_with(er, &default(None)).unwrap();
    assert_eq!(
        attribute_values(&er, "font-weight")
            .into_iter()
            .filter(|w| *w == "600")
            .count(),
        1
    );
}

#[test]
fn boxes_take_width_classes_and_share_the_size_of_their_line() {
    let renderer = Renderer::new(&Value::empty_object());
    // A chain from top to bottom, with a shortcut and a way back, stands in one column: its
    // boxes take the widest class among them.
    let review = "flowchart TD\n  write[Write the guide] --> review[Review it]\n  review --> approve[Approve it]\n  approve --> publish[Publish it]\n  write -->|typo fix| publish\n  review -->|changes requested| write\n";
    let svg = renderer.render_with(review, &default(None)).unwrap();
    let widths: Vec<f64> = ["write", "review", "approve", "publish"]
        .iter()
        .map(|id| node_size(&svg, id).0)
        .collect();
    assert!(widths.iter().all(|width| *width == widths[0]), "{widths:?}");
    assert_eq!((widths[0] - 104.0) % 24.0, 0.0, "{widths:?}");
    // The main edges meet the boxes in the middle.
    for (from, to) in [("review", "approve"), ("approve", "publish")] {
        let (x, _) = node_middle(&svg, from);
        assert_eq!(x, node_middle(&svg, to).0, "{from} and {to}");
    }

    // Siblings from top to bottom stand in one rank and share their height: their tops and
    // bottoms line up, a one-line box beside a two-line box.
    let fan = "flowchart TD\n  open([Open]) --> cached{Cached?}\n  cached -->|yes| stored[Take the previously stored page]\n  cached -->|no| render[Render]\n";
    let svg = renderer.render_with(fan, &default(None)).unwrap();
    let (stored, render) = (node_size(&svg, "stored"), node_size(&svg, "render"));
    assert!(stored.1 > 46.0, "two lines: {stored:?}");
    assert_eq!(stored.1, render.1);
    assert_eq!(node_middle(&svg, "stored").1, node_middle(&svg, "render").1);
    // A wrapped label in a box that grows to the width of its line wraps again where it fits on
    // fewer lines, and the box's height follows.
    let rewrap = "flowchart LR\n  A[Start] --> B[Lay out another diagram]\n  A --> C[Measure_every_single_label]\n";
    let svg = renderer.render_with(rewrap, &default(None)).unwrap();
    assert_eq!(node_size(&svg, "B"), node_size(&svg, "C"));
    assert_eq!(node_size(&svg, "B").1, 46.0, "one line");
    // A much wider box of a line keeps its own class and widens no other box.
    let outlier = "flowchart TD\n  A[Plan] --> B[A step with a much longer name than the others have]\n  B --> C[Ship]\n";
    let svg = renderer.render_with(outlier, &default(None)).unwrap();
    assert_eq!(node_size(&svg, "A").0, 104.0);
    assert_eq!(node_size(&svg, "C").0, 104.0);

    // A state takes its class above its least width of 136, and a chain of states one width.
    let states = "stateDiagram-v2\n  [*] --> Draft\n  Draft --> In_editorial_review\n  In_editorial_review --> Published\n";
    let svg = renderer.render_with(states, &default(None)).unwrap();
    let widths: Vec<f64> = ["Draft", "In_editorial_review", "Published"]
        .iter()
        .map(|id| state_box(&svg, id).2)
        .collect();
    assert!(
        widths[1] > 136.0 && (widths[1] - 136.0) % 24.0 == 0.0,
        "{widths:?}"
    );
    assert!(widths.iter().all(|width| *width == widths[0]), "{widths:?}");
}

/// Whether the route of an edge is one straight line along the flow from top to bottom.
fn straight_down(points: &[(f64, f64)]) -> bool {
    points
        .windows(2)
        .all(|part| (part[0].0 - part[1].0).abs() < 0.5)
}

#[test]
fn twins_run_as_two_straight_parallel_lines() {
    let renderer = Renderer::new(&Value::empty_object());
    // Two labeled transitions between two states: the states grow until both run straight.
    let states = "stateDiagram-v2\n  [*] --> Draft\n  Draft --> Review : submit\n  Review --> Draft : request changes\n  Review --> Published : approve\n";
    let svg = renderer.render_with(states, &default(None)).unwrap();
    // `edge1` is `submit`, `edge2` is `request changes`.
    let (submit, request) = (route(&svg, "edge1"), route(&svg, "edge2"));
    assert!(
        straight_down(&submit) && straight_down(&request),
        "{submit:?} {request:?}"
    );
    assert!(
        (submit[0].0 - request[0].0).abs() > 60.0,
        "two lines, side by side"
    );
    let (draft, review) = (state_box(&svg, "Draft"), state_box(&svg, "Review"));
    assert_eq!(draft.2, review.2);
    assert!(draft.2 > 136.0);

    // A flowchart's labeled edge back beside an unlabeled one: the unlabeled runs on the axis,
    // the labeled one straight beside it.
    let flow = "flowchart TD\n  A[Write the guide] --> B[Review it]\n  B -->|changes requested| A\n  B --> C[Publish it]\n";
    let svg = renderer.render_with(flow, &default(None)).unwrap();
    let (forward, back) = (route(&svg, "L_A_B_0"), route(&svg, "L_B_A_0"));
    assert!(
        straight_down(&forward) && straight_down(&back),
        "{forward:?} {back:?}"
    );
    assert_eq!(forward[0].0, node_middle(&svg, "A").0);
    assert!(
        back[0].0 - forward[0].0 > 60.0,
        "the label stands beside the axis"
    );

    // Two long labels: both nodes grow, both edges stay straight.
    let long = "flowchart TD\n  A[Open] -->|a much longer label on this edge| B[Closed]\n  B -->|another rather long label here| A\n";
    let svg = renderer.render_with(long, &default(None)).unwrap();
    assert!(straight_down(&route(&svg, "L_A_B_0")));
    assert!(straight_down(&route(&svg, "L_B_A_0")));

    // An edge back with a label and one that skips ahead from the same node share both sides of
    // the axis, and the one back runs straight beside it.
    let review = "flowchart TD\n  W[Write the guide] --> R[Review it]\n  R --> A[Approve it]\n  A --> P[Publish it]\n  W -->|typo fix| P\n  R -->|changes requested| W\n";
    for direction in ["TD", "LR"] {
        let text = review.replace("flowchart TD", &format!("flowchart {direction}"));
        let svg = renderer.render_with(&text, &default(None)).unwrap();
        let (axis, back, skip) = (
            route(&svg, "L_W_R_0"),
            route(&svg, "L_R_W_0"),
            route(&svg, "L_W_P_0"),
        );
        let across = |point: (f64, f64)| if direction == "TD" { point.0 } else { point.1 };
        let straight = |points: &[(f64, f64)]| {
            points
                .windows(2)
                .all(|part| (across(part[0]) - across(part[1])).abs() < 0.5)
        };
        assert!(
            straight(&axis) && straight(&back),
            "{direction}: {axis:?} {back:?}"
        );
        let side = |points: &[(f64, f64)]| (across(points[0]) - across(axis[0])).signum();
        assert_eq!(side(&back), -side(&skip), "{direction}: {back:?} {skip:?}");
    }

    // An edge that skips ahead from the twins' node moves to the far side of the axis, so the
    // labeled twin runs straight beside it.
    let beside = "flowchart TD\n  A[Write] --> B[Review]\n  B -->|changes| A\n  A --> C[Publish]\n  B --> C\n";
    let svg = renderer.render_with(beside, &default(None)).unwrap();
    assert!(straight_down(&route(&svg, "L_B_A_0")));
}

/// The lines of the name of the first entity in an SVG.
fn entity_name_lines(svg: &str) -> usize {
    let start = svg.find("<g class=\"label name\"").expect("an entity name");
    let end = svg[start..].find("</text>").expect("the name closes") + start;
    svg[start..end].matches("text-outer-tspan row").count()
}

#[test]
fn the_name_of_an_entity_without_attributes_wraps_at_the_er_wrapping_width() {
    let render = |config: serde_json::Value, text: &str| {
        Renderer::new(&Value::from(config))
            .render_with(text, &default(None))
            .unwrap()
    };
    let bare = "erDiagram\n  \"A rather long entity name\" ||--|| B : has\n";
    assert_eq!(entity_name_lines(&render(serde_json::json!({}), bare)), 2);
    let wide = serde_json::json!({ "er": { "wrappingWidth": 400 } });
    assert_eq!(entity_name_lines(&render(wide, bare)), 1);
    // A word wider than the width stays whole, and a table keeps its name on one line.
    let word = "erDiagram\n  CUSTOMER_ACCOUNT_HOLDER_RECORD ||--|| B : has\n";
    assert_eq!(entity_name_lines(&render(serde_json::json!({}), word)), 1);
    let table = "erDiagram\n  \"A rather long entity name\" {\n    string id\n  }\n";
    assert_eq!(entity_name_lines(&render(serde_json::json!({}), table)), 1);
}

#[test]
fn a_json_diagram_reads_its_settings_from_the_site_and_the_text() {
    let document = "json\n{\"a\": {\"b\": {\"c\": 1}}}";
    let boxes = |site: serde_json::Value, text: &str| {
        let svg = Renderer::new(&Value::from(site)).render(text).unwrap();
        svg.matches("class=\"json-box ").count()
    };
    assert_eq!(boxes(serde_json::json!({}), document), 3);
    let site = serde_json::json!({ "json": { "collapseDepth": 1 } });
    assert_eq!(boxes(site.clone(), document), 2);
    let text = format!("%%{{init: {{\"json\": {{\"collapseDepth\": 0}}}}}}%%\n{document}");
    assert_eq!(boxes(site, &text), 1);
}

#[test]
fn short_phrases_fit_in_both_processes_and_terminals() {
    for shape in [
        "[Reader opens a page]",
        "([Reader opens a page])",
        "[Take the stored page]",
    ] {
        let source = format!("flowchart TD\n  A{shape}\n");
        let lines = |config: Value| {
            let svg = render_default(&source, &config, None);
            nodes(&svg).matches("text-outer-tspan row").count()
        };
        assert_eq!(lines(Value::empty_object()), 1, "{shape}");
        // An explicitly chosen width still wins, even at the schema default.
        assert_eq!(
            lines(Value::from(
                serde_json::json!({"flowchart":{"wrappingWidth":120}})
            )),
            2,
            "{shape}"
        );
    }
}

#[test]
fn cards_share_a_type_scale_and_honor_authored_sizes() {
    let class = "classDiagram\n  class Book {\n    +String name\n  }\n";
    let er = "erDiagram\n  BOOK {\n    string name PK\n  }\n";
    for source in [class, er] {
        let svg = render_default(source, &Value::empty_object(), None);
        for size in [18, 16, 14] {
            assert!(
                nodes(&svg).contains(&format!("font-size:{size}px;")),
                "{source}: {size}"
            );
        }
    }
    for source in [class, er, "json\n{\"name\":3}\n", "yaml\nname: 3\n"] {
        for (settings, size) in [
            (serde_json::json!({}), 16),
            (serde_json::json!({"fontSize": 21}), 21),
            (
                serde_json::json!({"themeVariables": {"fontSize": "24px"}}),
                24,
            ),
            (
                serde_json::json!({"fontSize": 21, "themeVariables": {"fontSize": "14px"}}),
                14,
            ),
        ] {
            let svg = render_default(source, &Value::from(settings), None);
            let body = if source == class || source == er {
                nodes(&svg)
            } else {
                style_sheet(&svg)
            };
            assert!(
                body.contains(&format!("font-size:{size}px;")),
                "{source}: {size}"
            );
        }
    }
}

#[test]
fn only_automatic_value_axes_with_bars_expand_to_zero() {
    let renderer = Renderer::new(&Value::empty_object());
    for direction in ["", " horizontal"] {
        let draw = |range: &str, plots: &str| {
            let source = format!(
                "xychart{direction}\n  x-axis [a, b]\n  y-axis \"Units\" {range}\n  {plots}\n"
            );
            renderer.render_with(&source, &default(None)).unwrap()
        };
        for (plots, range) in [
            ("bar [45, 60]", "0 --> 60"),
            ("bar [-60, -45]", "-60 --> 0"),
            ("line [50, 60]\n  bar [45, 55]", "0 --> 60"),
            ("bar [7, 7]", "0 --> 7"),
            ("line [45, 60]", "45 --> 60"),
        ] {
            assert!(draw("", plots) == draw(range, plots), "{direction} {plots}");
        }
        // The same endpoints as the data can also be an explicit, cropped range.
        assert!(draw("45 --> 60", "bar [45, 60]") != draw("", "bar [45, 60]"));
    }
}

#[test]
fn state_names_get_room_and_transitions_share_one_gap() {
    let source = "stateDiagram-v2\n Draft --> Review : submit\n";
    let svg = render_default(source, &Value::empty_object(), None);
    let draft = state_box(&svg, "Draft");
    let review = state_box(&svg, "Review");
    assert_eq!(draft.3, 46.0);
    assert_eq!(draft.3, review.3);
    let gap = review.1 - draft.1 - draft.3;
    assert!((44.0..80.0).contains(&gap), "{gap}");
    assert!(!style_sheet(&svg).contains("filter:url(#d-drop-shadow)"));
    for settings in [
        serde_json::json!({"fontSize": 21}),
        serde_json::json!({"themeVariables":{"fontSize": "21px"}}),
    ] {
        let custom = render_default(source, &Value::from(settings), None);
        assert!(state_box(&custom, "Draft").3 > draft.3);
    }
}

#[test]
fn an_er_row_aligns_neighboring_tables_without_stretching_small_cards() {
    let text = "erDiagram\n direction LR\n A ||--|| B : joins\n B ||--|| C : owns\n A {\n int id PK\n }\n B {\n int id PK\n string name\n }\n C {\n int id PK\n int a\n int b\n }\n";
    let svg = render_default(text, &Value::empty_object(), None);
    let height = |name| {
        attribute_of_class(&entity(&svg, name), "outline", "height")[0]
            .parse::<f64>()
            .unwrap()
    };
    assert_eq!(height("B"), height("C"));
    assert!(height("A") < height("B"));
}

#[test]
fn an_invalid_xy_plot_reports_a_parse_error_before_scaling() {
    let renderer = Renderer::new(&Value::empty_object());
    assert!(
        renderer
            .render_with("xychart\n bar [1, broken]\n", &default(None))
            .is_err()
    );
}

#[test]
fn checking_bars_with_an_overflowing_number_does_not_require_a_finite_scale() {
    let renderer = Renderer::new(&Value::empty_object());
    let huge = "9".repeat(400);
    for values in [huge.clone(), format!("1, {huge}")] {
        let source = format!("xychart\n bar [{values}]\n");
        assert!(renderer.diagram_warnings(&source).unwrap().is_empty());
    }
}

#[test]
fn a_retry_can_return_past_intermediate_steps_with_one_bend() {
    for direction in ["TD", "BT", "LR", "RL"] {
        let text = format!(
            "flowchart {direction}\n A[Build] --> B[Draw] --> C{{OK?}}\n C -->|yes| D[Publish]\n C -->|no| F[Fix] --> A\n"
        );
        let svg = render_default(&text, &Value::empty_object(), None);
        let across = |(x, y)| {
            if matches!(direction, "TD" | "BT") {
                x
            } else {
                y
            }
        };
        let along = |(x, y)| {
            if matches!(direction, "TD" | "BT") {
                y
            } else {
                x
            }
        };
        for step in ["B", "C", "D"] {
            assert_eq!(
                across(node_middle(&svg, "A")),
                across(node_middle(&svg, step))
            );
        }
        let points = route(&svg, "L_F_A_0");
        assert_eq!(points.len(), 3);
        assert_eq!(across(points[0]), across(points[1]));
        assert_eq!(along(points[1]), along(points[2]));
        assert_eq!(along(points[1]), along(node_middle(&svg, "A")));
    }
}

#[test]
fn a_wide_participant_only_spreads_its_own_neighbors() {
    let source = "sequenceDiagram\n participant ServiceWithAnUnusuallyLongName\n participant B\n participant C\n ServiceWithAnUnusuallyLongName->>B: hi\n B->>C: ok\n";
    let svg = render_default(source, &Value::empty_object(), None);
    let xs = lifelines(&svg);
    assert!(xs[1] - xs[0] > 212.);
    assert_eq!(xs[2] - xs[1], 212.);
}
