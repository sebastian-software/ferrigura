use ferrigura::{LayoutEngine, RenderOptions, Renderer, Value};

fn renderer() -> Renderer {
    Renderer::builder(&Value::empty_object()).with_all().build()
}

#[test]
fn explicit_elk_preserves_the_output_with_a_supplied_id() {
    let renderer = renderer();
    let source = "---\nconfig:\n  layout: dagre\n---\nflowchart LR\nA --> B";
    let options = RenderOptions {
        id: Some("example".to_owned()),
        ..RenderOptions::default()
    };
    assert_eq!(
        renderer
            .render_with_engine(source, &options, LayoutEngine::Elk)
            .unwrap(),
        renderer.render_with(source, &options).unwrap(),
    );
    let error = renderer
        .render_with_engine(
            "gantt\n  title Plan",
            &RenderOptions::default(),
            LayoutEngine::Elk,
        )
        .unwrap_err();
    assert!(error.to_string().contains("ELK is not available"));
}

#[test]
fn derived_ids_distinguish_explicit_and_automatic_layout() {
    let renderer = renderer();
    let text = "mindmap\n  root((Start))\n    Work\n    Play";
    let automatic = renderer.render(text).unwrap();
    let elk = renderer
        .render_with_engine(text, &RenderOptions::default(), LayoutEngine::Elk)
        .unwrap();
    let automatic = roxmltree::Document::parse(&automatic).unwrap();
    let elk = roxmltree::Document::parse(&elk).unwrap();
    assert_ne!(
        automatic.root_element().attribute("id").unwrap(),
        elk.root_element().attribute("id").unwrap()
    );
}

#[cfg(not(feature = "tala"))]
#[test]
fn tala_request_in_a_default_build_has_an_actionable_error() {
    let error = renderer()
        .render_with_engine(
            "flowchart LR\nA[Node]",
            &RenderOptions::default(),
            LayoutEngine::Tala,
        )
        .unwrap_err();
    assert!(error.to_string().contains("enable the tala Cargo feature"));
}

#[cfg(feature = "tala")]
#[test]
fn tala_uses_native_placement_and_routing_without_falling_back() {
    let renderer = renderer();
    let options = RenderOptions {
        id: Some("example".to_owned()),
        ..RenderOptions::default()
    };
    let source = "---\nconfig:\n  layout: elk\n---\nflowchart TB\nA[Worker] -->|retry| A";
    let render = || {
        renderer
            .render_with_engine(source, &options, LayoutEngine::Tala)
            .unwrap()
    };
    let svg = render();
    assert_eq!(svg, render());
    assert_ne!(svg, renderer.render_with(source, &options).unwrap());
    let root = roxmltree::Document::parse(&svg).unwrap();
    assert_eq!(root.root_element().tag_name().name(), "svg");
    assert!(root.descendants().any(|node| node.text() == Some("retry")));

    let error = renderer
        .render_with_engine("gantt\n  title Plan", &options, LayoutEngine::Tala)
        .unwrap_err();
    assert!(error.to_string().contains("only available for flowcharts"));
}

#[cfg(feature = "tala")]
#[test]
fn tala_draws_connected_paths_and_bounded_nested_subgraphs() {
    let renderer = renderer();
    let options = RenderOptions::default();
    for (text, labels) in [
        (
            "flowchart LR\nAlpha --> Beta\nAlpha --> Gamma",
            &["Alpha", "Beta", "Gamma"][..],
        ),
        (
            "flowchart LR\nsubgraph System\nA[Worker]\nC[Store]\nend\nA --> B[Queue]",
            &["System", "Worker", "Store", "Queue"][..],
        ),
        (
            "flowchart LR\nA[Alpha] -->|ok| B[Beta]",
            &["Alpha", "Beta", "ok"][..],
        ),
        ("flowchart LR\nA(Alpha) --> B(Beta)", &["Alpha", "Beta"][..]),
        (
            "flowchart LR\nAlpha -->|Ready| Beta --> Gamma --> Delta",
            &["Alpha", "Beta", "Gamma", "Delta", "Ready"][..],
        ),
        (
            "flowchart TB\nsubgraph Outer\nsubgraph Inner\nA[Worker]\nend\nend",
            &["Outer", "Inner", "Worker"][..],
        ),
        (
            "flowchart LR\nsubgraph System\nA[Worker]\nend\nA --> B[Queue]",
            &["System", "Worker", "Queue"][..],
        ),
        (
            "flowchart LR\nSensor -->|reading| Panel\nSensor -->|rate| Panel",
            &["Sensor", "Panel", "reading", "rate"][..],
        ),
        (
            "flowchart TB\nsubgraph Left\nA[Worker]\nend\nsubgraph Right\nB[Queue]\nend",
            &["Left", "Worker", "Right", "Queue"][..],
        ),
    ] {
        let svg = renderer
            .render_with_engine(text, &options, LayoutEngine::Tala)
            .unwrap_or_else(|error| panic!("{text}: {error}"));
        let xml = roxmltree::Document::parse(&svg).unwrap();
        for label in labels {
            assert!(
                xml.descendants().any(|node| node.text() == Some(label)),
                "{label}"
            );
        }
    }
}

#[cfg(feature = "tala")]
#[test]
fn tala_draws_resized_nonrectangular_nodes_in_a_cycle() {
    let renderer = renderer();
    let options = RenderOptions::default();
    for (shape, outline) in [
        ("diam", "polygon"),
        ("circ", "circle"),
        ("stadium", "path"),
        ("cyl", "path"),
        ("hex", "polygon"),
    ] {
        let node = if shape == "diam" {
            "B{Ok?}".to_owned()
        } else {
            format!("B@{{ shape: {shape}, label: 'Ok?' }}")
        };
        let source = format!("flowchart TD\nA --> {node}\nB -->|yes| C\nB -->|no| A");
        let svg = renderer
            .render_with_engine(&source, &options, LayoutEngine::Tala)
            .unwrap_or_else(|error| panic!("{shape}: {error}"));
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let decision = xml
            .descendants()
            .find(|node| {
                node.attribute("id")
                    .is_some_and(|id| id.ends_with("-flowchart-B-1"))
            })
            .unwrap_or_else(|| panic!("missing {shape} node"));
        let outline = decision
            .descendants()
            .find(|node| node.has_tag_name(outline))
            .unwrap_or_else(|| panic!("missing {shape} outline"));
        // The shape is drawn again at the size TALA returns, not scaled into it.
        assert!(
            outline
                .ancestors()
                .take_while(|node| *node != decision)
                .all(|node| {
                    node.attribute("transform")
                        .is_none_or(|transform| !transform.starts_with("matrix("))
                }),
            "{shape}"
        );
        assert!(
            decision
                .descendants()
                .all(|node| node.attribute("vector-effect").is_none()),
            "{shape}"
        );
        assert!(decision.children().any(|label| {
            label.attribute("class") == Some("label")
                && label
                    .attribute("transform")
                    .is_some_and(|transform| transform.starts_with("translate("))
        }));
        assert!(
            decision
                .descendants()
                .any(|node| node.text() == Some("Ok?")),
            "{shape}"
        );
        assert_eq!(
            xml.descendants()
                .filter(|node| is_flowchart_edge(*node))
                .count(),
            3
        );
    }
}

#[cfg(feature = "tala")]
#[test]
fn tala_attaches_arrows_to_the_resized_stadium_border() {
    let source = r#"flowchart TB
B@{ shape: stadium, label: "Handle this request" }
A0 --> B
B --> C0
A1 --> B
B --> C1
A2 --> B
B --> C2
A3 --> B
B --> C3
C0 --> A3"#;
    let svg = renderer()
        .render_with_engine(source, &RenderOptions::default(), LayoutEngine::Tala)
        .unwrap();
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let element = |suffix: &str| {
        xml.descendants()
            .find(|node| node.attribute("id").is_some_and(|id| id.ends_with(suffix)))
            .unwrap_or_else(|| panic!("missing {suffix}"))
    };
    let stadium = element("-flowchart-B-0");
    let numbers = |value: &str| {
        value
            .split([' ', ',', '(', ')'])
            .filter_map(|part| part.parse::<f64>().ok())
            .collect::<Vec<_>>()
    };
    let center = numbers(stadium.attribute("transform").unwrap());
    let outline = stadium
        .descendants()
        .find(|node| node.has_tag_name("path"))
        .unwrap();
    assert!(outline.ancestors().all(|node| {
        node.attribute("transform")
            .is_none_or(|t| !t.starts_with("matrix("))
    }));
    let path = numbers(outline.attribute("d").unwrap().trim_start_matches('M'));
    let (left_cap, top) = (path[0], path[1]);
    let border = center[1] + top;

    let incoming = element("-L_A3_B_0");
    assert!(incoming.attribute("marker-end").is_some());
    let end = incoming.attribute("d").unwrap().rsplit_once('L').unwrap().1;
    // The marker offset pulls the path back four units from the stadium's flat top.
    let end_y = numbers(end)[1];
    assert!(
        (end_y - (border - 4.0)).abs() < 1e-6,
        "end {end_y}, border {border}"
    );

    let outgoing = element("-L_B_C0_0");
    let start = outgoing
        .attribute("d")
        .unwrap()
        .trim_start_matches('M')
        .split_once('L')
        .unwrap()
        .0;
    // Check the radius on the curved left end, around the node's center.
    let point = numbers(start);
    let (x, y) = (point[0] - center[0], point[1] - center[1]);
    // The intersection uses chords of the sampled outline.
    assert!(x < left_cap && ((x - left_cap).hypot(y) - top.abs()).abs() < 0.05);
}

/// Every shape name a flowchart's `@{ shape: … }` accepts. The registry's other names, such as
/// `rectWithTitle` or `erBox`, belong to other diagram types, and the flowchart parser refuses them.
#[cfg(feature = "tala")]
const FLOWCHART_SHAPES: &[&str] = &[
    "state",
    "choice",
    "note",
    "composite",
    "icon",
    "anchor",
    "rect",
    "proc",
    "process",
    "rectangle",
    "rounded",
    "event",
    "stadium",
    "terminal",
    "pill",
    "fr-rect",
    "subprocess",
    "subproc",
    "framed-rectangle",
    "subroutine",
    "cyl",
    "db",
    "database",
    "cylinder",
    "datastore",
    "data-store",
    "folder",
    "directory",
    "bucket",
    "console",
    "browser",
    "person",
    "circle",
    "circ",
    "bang",
    "cloud",
    "diam",
    "decision",
    "diamond",
    "question",
    "hex",
    "hexagon",
    "prepare",
    "lean-r",
    "lean-right",
    "in-out",
    "lean-l",
    "lean-left",
    "out-in",
    "trap-b",
    "priority",
    "trapezoid-bottom",
    "trapezoid",
    "trap-t",
    "manual",
    "trapezoid-top",
    "inv-trapezoid",
    "dbl-circ",
    "double-circle",
    "doublecircle",
    "text",
    "notch-rect",
    "card",
    "notched-rectangle",
    "lin-rect",
    "lined-rectangle",
    "lined-process",
    "lin-proc",
    "shaded-process",
    "sm-circ",
    "start",
    "small-circle",
    "fr-circ",
    "stop",
    "framed-circle",
    "fork",
    "join",
    "hourglass",
    "collate",
    "brace",
    "comment",
    "brace-l",
    "brace-r",
    "braces",
    "bolt",
    "com-link",
    "lightning-bolt",
    "doc",
    "document",
    "delay",
    "half-rounded-rectangle",
    "h-cyl",
    "das",
    "horizontal-cylinder",
    "lin-cyl",
    "disk",
    "lined-cylinder",
    "curv-trap",
    "curved-trapezoid",
    "display",
    "div-rect",
    "div-proc",
    "divided-rectangle",
    "divided-process",
    "tri",
    "extract",
    "triangle",
    "win-pane",
    "internal-storage",
    "window-pane",
    "f-circ",
    "junction",
    "filled-circle",
    "notch-pent",
    "loop-limit",
    "notched-pentagon",
    "flip-tri",
    "manual-file",
    "flipped-triangle",
    "sl-rect",
    "manual-input",
    "sloped-rectangle",
    "docs",
    "documents",
    "st-doc",
    "stacked-document",
    "st-rect",
    "procs",
    "processes",
    "stacked-rectangle",
    "bow-rect",
    "stored-data",
    "bow-tie-rectangle",
    "cross-circ",
    "summary",
    "crossed-circle",
    "tag-doc",
    "tagged-document",
    "tag-rect",
    "tagged-rectangle",
    "tag-proc",
    "tagged-process",
    "flag",
    "paper-tape",
    "odd",
    "lin-doc",
    "lined-document",
];

/// Lays a flowchart out with TALA and returns the distance of every edge end from the drawn outline
/// of the nodes TALA lays out as another shape.
#[cfg(feature = "tala")]
fn outline_gaps(text: &str) -> Vec<(String, String, f64)> {
    ferrigura::probes::with_flowchart_probe(
        text,
        &Value::empty_object(),
        &RenderOptions::default(),
        ferrigura_render::flowchart::pilot::tala_outline_gaps,
    )
    .unwrap_or_else(|error| panic!("{error}\n{text}"))
}

#[cfg(feature = "tala")]
fn assert_on_outline(text: &str, gaps: &[(String, String, f64)]) {
    for (edge, node, gap) in gaps {
        assert!(gap.abs() < 0.01, "{edge} ends {gap} from {node}\n{text}");
    }
}

#[cfg(feature = "tala")]
#[test]
fn tala_ends_edges_on_the_outlines_of_bracket_shapes() {
    // The bracket forms name some shapes the `@{ shape: … }` form does not;
    // `assert_hub_shapes_fit` covers that form.
    for node in [
        "H[/Hub/]",
        "H[\\Hub\\]",
        "H[/Hub\\]",
        "H[\\Hub/]",
        "H>Hub]",
        "H(((Hub)))",
        "H(-Hub-)",
    ] {
        let text = format!("flowchart LR\nA --> {node}\nB --> H\nH --> C\nH --> D");
        assert_on_outline(&text, &outline_gaps(&text));
    }
}

// TALA grows a hub to give its edges room on each side. Every shape is drawn again inside the box
// TALA returns, as it is drawn for a longer label, without scaling its outline.
#[cfg(feature = "tala")]
fn assert_hub_shapes_fit(direction: &str) {
    for shape in FLOWCHART_SHAPES {
        let text = format!(
            "flowchart {direction}\nA[In] --> H@{{ shape: {shape}, label: \"Hub\" }}\n\
             B[In] --> H\nC[In] --> H\nH --> D[Out]\nH -->|label| E[Out]\nH --> F[Out]\n\
             H --> G[Out]\nF --> A"
        );
        let (svg, gaps, boxes) = ferrigura::probes::with_flowchart_probe(
            &text,
            &Value::empty_object(),
            &RenderOptions::default(),
            ferrigura_render::flowchart::pilot::tala_report,
        )
        .unwrap_or_else(|error| panic!("{error}\n{text}"));
        assert!(!svg.contains("vector-effect"), "{direction} {shape}");
        assert!(!svg.contains("matrix("), "{direction} {shape}");
        assert_on_outline(&text, &gaps);
        for (node, (_, _, width, height), (drawn_width, drawn_height)) in boxes {
            assert!(
                drawn_width <= width + 0.01 && drawn_height <= height + 0.01,
                "{direction} {shape}: {node} draws {drawn_width}x{drawn_height} in \
                 {width}x{height}"
            );
        }
    }
}

// A pinned node keeps its box where it is pinned, whatever its shape: a shape TALA grows is drawn
// again inside that box, a symbol keeps its size at its center, and the edges end on the drawn
// outline.
#[cfg(feature = "tala")]
#[test]
fn tala_keeps_pinned_hubs_of_every_shape_at_their_pins() {
    for shape in FLOWCHART_SHAPES {
        let text = format!(
            "flowchart LR\nA[In]@{{ x: 0, y: 0 }}\nH@{{ shape: {shape}, label: \"Hub\" }}\n\
             H@{{ x: 300, y: 40 }}\nA --> H\nB[In] --> H\nC[In] --> H\nH --> D[Out]\n\
             H -->|label| E[Out]\nH --> F[Out]\nH --> G[Out]\nF --> A"
        );
        let (_, gaps, boxes) = ferrigura::probes::with_flowchart_probe(
            &text,
            &Value::empty_object(),
            &RenderOptions::default(),
            ferrigura_render::flowchart::pilot::tala_report,
        )
        .unwrap_or_else(|error| panic!("{error}\n{text}"));
        assert_on_outline(&text, &gaps);
        for (node, (x, y, width, height), (drawn_width, drawn_height)) in boxes {
            assert!(
                drawn_width <= width + 0.01 && drawn_height <= height + 0.01,
                "{shape}: {node} draws {drawn_width}x{drawn_height} in {width}x{height}"
            );
            let pin = match node.as_str() {
                "A" => (0.0, 0.0),
                "H" => (300.0, 40.0),
                _ => continue,
            };
            assert!(
                (x - pin.0).abs() < 1e-9 && (y - pin.1).abs() < 1e-9,
                "{shape}: {node} at {x},{y} instead of {pin:?}"
            );
        }
    }
}

#[cfg(feature = "tala")]
#[test]
fn tala_draws_every_hub_shape_inside_its_box_top_to_bottom() {
    assert_hub_shapes_fit("TB");
}

#[cfg(feature = "tala")]
#[test]
fn tala_draws_every_hub_shape_inside_its_box_bottom_to_top() {
    assert_hub_shapes_fit("BT");
}

#[cfg(feature = "tala")]
#[test]
fn tala_draws_every_hub_shape_inside_its_box_left_to_right() {
    assert_hub_shapes_fit("LR");
}

#[cfg(feature = "tala")]
#[test]
fn tala_draws_every_hub_shape_inside_its_box_right_to_left() {
    assert_hub_shapes_fit("RL");
}

#[cfg(feature = "tala")]
#[test]
fn tala_ends_edges_on_outlines_in_every_direction_and_in_groups() {
    for direction in ["TB", "BT", "LR", "RL"] {
        let text = format!(
            r#"flowchart {direction}
  subgraph G[Group]
    P[/Parallel/] -->|to tri| Q@{{ shape: tri, label: "Tri" }}
    Q --> R@{{ shape: doc, label: "Doc" }}
    R --> R
  end
  X(((Double))) --> P
  R -->|back| X
  R --> Y@{{ shape: fork }}
  Y --> J@{{ shape: junction }}
  K@{{ shape: anchor }} --> J
  L@{{ shape: choice }} --> J
  J --> Z@{{ shape: stop }}
  S@{{ shape: start }} --> L
  L --> V@{{ shape: hourglass, label: "Collate" }}
  V --> W@{{ shape: bolt }}
  W --> H@{{ shape: h-cyl, label: "Disk" }}
  H --> X"#
        );
        let gaps = outline_gaps(&text);
        assert!(gaps.len() >= 30, "{direction}: {}", gaps.len());
        assert_on_outline(&text, &gaps);
    }
}

#[cfg(feature = "tala")]
#[test]
fn tala_ends_edges_on_the_drawings_and_captions_of_bpmn_shapes() {
    for direction in ["TB", "BT", "LR", "RL"] {
        let text = format!(
            r#"flowchart {direction}
  S@{{ shape: bpmn-start, label: "Order received" }} -->|again| S
  S --> T@{{ shape: bpmn-activity, label: "Check stock" }}
  subgraph P[Warehouse]
    T --> G@{{ shape: bpmn-gateway, label: "Is it still<br/>in stock?" }}
    G -->|again| G
    G --> W@{{ shape: bpmn-intermediate, label: "Wait for pickup" }}
    G --> B@{{ shape: bpmn-boundary, label: "Supplier timeout" }}
  end
  W --> E@{{ shape: bpmn-end, label: "Order shipped" }}
  B --> E
  T -.-> D@{{ shape: bpmn-data, label: "Order" }}
  W -.-> D
  T -.-> I@{{ shape: bpmn-data-store, label: "Inventory" }}
  I -.-> I
  N@{{ shape: bpmn-annotation, label: "Once per hour" }} -.- T"#
        );
        let gaps = outline_gaps(&text);
        assert_eq!(gaps.len(), 26, "{direction}");
        assert_on_outline(&text, &gaps);
    }
}

#[cfg(feature = "tala")]
#[test]
fn tala_renders_a_chain_past_the_probe_limits() {
    use std::fmt::Write as _;

    let mut source = String::from("flowchart LR\n");
    for index in 0..33 {
        writeln!(source, "N{index} --> N{}", index + 1).unwrap();
    }
    let svg = renderer()
        .render_with_engine(&source, &RenderOptions::default(), LayoutEngine::Tala)
        .unwrap();
    let xml = roxmltree::Document::parse(&svg).unwrap();
    assert_eq!(
        xml.descendants()
            .filter(|node| is_flowchart_edge(*node))
            .count(),
        33
    );
    for index in 0..=33 {
        let label = format!("N{index}");
        assert!(
            xml.descendants().any(|node| node.text() == Some(&label)),
            "{label}"
        );
    }
}

#[cfg(feature = "tala")]
fn is_flowchart_edge(node: roxmltree::Node<'_, '_>) -> bool {
    node.has_tag_name("path")
        && node.attribute("class").is_some_and(|classes| {
            classes
                .split_whitespace()
                .any(|class| class == "flowchart-link")
        })
}

#[cfg(feature = "tala")]
#[test]
fn tala_uses_the_shared_theme_font_and_animation_path() {
    use ferrigura::{Animation, ColorScheme};

    let font = include_bytes!(
        "../../ferrigura-text/tests/fixtures/defaults/fonts/AtkinsonHyperlegibleMono-Regular.ttf"
    );
    let renderer = Renderer::builder(&Value::empty_object())
        .with_all()
        .font("Fixture Mono", font.to_vec())
        .unwrap()
        .build();
    let source = "flowchart LR\n A[Worker] -->|retry| A";
    let render = |options| {
        renderer
            .render_with_engine(source, &options, LayoutEngine::Tala)
            .unwrap()
    };
    let options = RenderOptions {
        color_scheme: Some(ColorScheme::Auto),
        id: Some("tala-styled".into()),
        ..RenderOptions::default()
    };
    let still = render(options.clone());
    assert!(still.contains("id=\"tala-styled\""));
    assert!(still.contains("light-dark("));
    assert!(still.contains("data:font/"));
    assert!(still.contains("--fg-font-"));
    assert!(!still.contains("data-draw-style"));

    let animated = render(RenderOptions {
        animation: Some(Animation::default()),
        ..options
    });
    assert!(animated.contains("data-draw-part=\"edge\""));
    assert!(animated.contains("prefers-reduced-motion:no-preference"));
}

#[cfg(feature = "tala")]
#[test]
fn tala_renders_more_than_thirty_two_edges() {
    let renderer = renderer();
    let source = format!("flowchart TB\n{}", "A -->|Retry| A\n".repeat(33));
    let svg = renderer
        .render_with_engine(&source, &RenderOptions::default(), LayoutEngine::Tala)
        .unwrap();
    let xml = roxmltree::Document::parse(&svg).unwrap();
    assert_eq!(
        xml.descendants()
            .filter(|node| node.is_text() && node.text() == Some("Retry"))
            .count(),
        33
    );
}

#[test]
fn explicit_elk_overrides_mindmap_layout_for_one_render() {
    let renderer = renderer();
    let map = "mindmap\n  root\n    alpha\n    beta\n      child\n";
    let elk = format!("---\nconfig:\n  layout: elk\n---\n{map}");
    let tidy = format!("---\nconfig:\n  layout: tidy-tree\n---\n{map}");
    let options = RenderOptions {
        id: Some("example".into()),
        ..RenderOptions::default()
    };
    let expected = renderer.render_with(&elk, &options).unwrap();
    for source in [map, &tidy, &elk] {
        let previous = renderer.render_with(source, &options).unwrap();
        let forced = renderer
            .render_with_engine(source, &options, LayoutEngine::Elk)
            .unwrap();
        assert!(forced == expected, "explicit layout for {source}");
        if source != elk {
            assert!(previous != forced);
        }
        assert!(renderer.render_with(source, &options).unwrap() == previous);
    }
}

#[test]
fn unavailable_elk_phases_use_supported_strategies() {
    let renderer = renderer();
    let source = |settings: &str| {
        format!(
            "---\nconfig:\n  layout: elk\n  elk: {{ {settings} }}\n---\nflowchart TD\nsubgraph S\nA --> B --> C --> A\nend\nC --> D"
        )
    };
    let options = RenderOptions {
        id: Some("example".to_owned()),
        ..RenderOptions::default()
    };
    let draw = |settings| renderer.render_with(&source(settings), &options).unwrap();
    for (requested, fallback) in [
        ("preset: modelOrder", "preset: depthFirst"),
        (
            "cycleBreakingStrategy: MODEL_ORDER",
            "cycleBreakingStrategy: DEPTH_FIRST",
        ),
        (
            "cycleBreakingStrategy: GREEDY_MODEL_ORDER",
            "cycleBreakingStrategy: DEPTH_FIRST",
        ),
        (
            "cycleBreakingStrategy: INTERACTIVE",
            "cycleBreakingStrategy: DEPTH_FIRST",
        ),
        (
            "nodePlacementStrategy: SIMPLE",
            "nodePlacementStrategy: BRANDES_KOEPF",
        ),
        (
            "nodePlacementStrategy: LINEAR_SEGMENTS",
            "nodePlacementStrategy: BRANDES_KOEPF",
        ),
        ("forceNodeModelOrder: true", "forceNodeModelOrder: false"),
        (
            "preset: modelOrder, cycleBreakingStrategy: GREEDY",
            "preset: depthFirst, cycleBreakingStrategy: GREEDY",
        ),
    ] {
        assert_eq!(draw(requested), draw(fallback), "{requested}");
    }
}

#[cfg(feature = "tala")]
#[test]
fn automatic_layout_only_switches_for_a_shorter_compact_cycle() {
    let renderer = renderer();
    let source = include_str!("../../../tools/tala-pilot/fixtures/delivery-cycle.mmd");
    let options = RenderOptions {
        id: Some("test".into()),
        ..Default::default()
    };
    for (text, engine) in [
        (source.to_owned(), LayoutEngine::Tala),
        (
            source.replace("Watch --> Plan", "Watch ~~~ Plan"),
            LayoutEngine::Elk,
        ),
        (
            source.replace("Watch --> Plan", "Watch ---> Plan"),
            LayoutEngine::Elk,
        ),
        (
            source.replace("Watch --> Plan", "Watch -->|redo| Plan"),
            LayoutEngine::Elk,
        ),
        (
            source.replace("Test --> Plan", "Build --> Plan"),
            LayoutEngine::Elk,
        ),
        (
            format!("---\nconfig:\n  layout: elk\n---\n{source}"),
            LayoutEngine::Elk,
        ),
        (
            source.replace("flowchart LR", "flowchart-elk LR"),
            LayoutEngine::Elk,
        ),
        (
            "flowchart LR\n A --> B --> C --> D".to_owned(),
            LayoutEngine::Elk,
        ),
    ] {
        let automatic = renderer.render_with(&text, &options).unwrap();
        let explicit = renderer
            .render_with_engine(&text, &options, engine)
            .unwrap();
        assert!(automatic == explicit, "expected {engine:?} for {text}");
    }
}

#[cfg(feature = "tala")]
#[test]
fn explicit_site_layout_wins_over_the_cycle_comparison() {
    let text = include_str!("../../../tools/tala-pilot/fixtures/delivery-cycle.mmd");
    let site = Value::from(serde_json::json!({"layout":"elk"}));
    let renderer = Renderer::builder(&site).with_all().build();
    let options = RenderOptions {
        id: Some("site".into()),
        ..Default::default()
    };
    let auto = renderer.render_with(text, &options).unwrap();
    assert!(
        auto == renderer
            .render_with_engine(text, &options, LayoutEngine::Elk)
            .unwrap()
    );
    assert!(
        auto != renderer
            .render_with_engine(text, &options, LayoutEngine::Tala)
            .unwrap()
    );
}

/// A Mermaid document can name TALA: front matter, an init directive and the site configuration
/// select it like the render call does, unless the call selects an engine or the header asks for
/// ELK. Another diagram type keeps its own layout.
#[cfg(feature = "tala")]
#[test]
fn a_document_that_names_tala_is_drawn_with_tala() {
    let renderer = renderer();
    let options = RenderOptions {
        id: Some("document".into()),
        ..Default::default()
    };
    let tala = |text: &str| {
        renderer
            .render_with_engine(text, &options, LayoutEngine::Tala)
            .unwrap()
    };
    let elk = |text: &str| {
        renderer
            .render_with_engine(text, &options, LayoutEngine::Elk)
            .unwrap()
    };
    let cycle = include_str!("../../../tools/tala-pilot/fixtures/delivery-cycle.mmd");
    // A labeled self-loop is outside the automatic comparison, so only the setting selects TALA.
    let self_loop = "flowchart TB\nA[Worker] -->|retry| A\n";
    for body in [cycle, self_loop] {
        let front_matter = format!("---\nconfig:\n  layout: tala\n---\n{body}");
        let directive = format!("%%{{init: {{\"layout\": \"tala\"}}}}%%\n{body}");
        for text in [&front_matter, &directive] {
            let drawn = renderer.render_with(text, &options).unwrap();
            assert!(drawn == tala(text), "expected TALA for {text}");
            assert!(drawn != elk(text), "expected TALA, not ELK, for {text}");
            assert!(
                ferrigura::render_with(text, &Value::empty_object(), &options).unwrap() == drawn,
                "the shared renderer reads the setting as well"
            );
        }
        let elk_header = front_matter.replace("flowchart ", "flowchart-elk ");
        assert!(renderer.render_with(&elk_header, &options).unwrap() == elk(&elk_header));
        let named_elk = format!("---\nconfig:\n  layout: elk\n---\n{body}");
        assert!(renderer.render_with(&named_elk, &options).unwrap() == elk(&named_elk));
    }

    let site = Value::from(serde_json::json!({"layout": "tala"}));
    let site_renderer = Renderer::builder(&site).with_all().build();
    assert!(
        site_renderer.render_with(self_loop, &options).unwrap()
            == site_renderer
                .render_with_engine(self_loop, &options, LayoutEngine::Tala)
                .unwrap()
    );
    let overridden = format!("---\nconfig:\n  layout: elk\n---\n{self_loop}");
    assert!(
        site_renderer.render_with(&overridden, &options).unwrap()
            == site_renderer
                .render_with_engine(&overridden, &options, LayoutEngine::Elk)
                .unwrap(),
        "the document's setting overrides the site's"
    );

    let class = "classDiagram\n  Animal <|-- Duck\n";
    let named = format!("---\nconfig:\n  layout: tala\n---\n{class}");
    assert_eq!(
        renderer.render_with(&named, &options).unwrap(),
        renderer
            .render_with(&named.replace("layout: tala", "layout: elk"), &options)
            .unwrap()
    );
}

/// A document's `layout: tala` is a preference: when TALA cannot lay out the measured graph, the
/// flowchart is drawn with ELK as if no layout were named, while the same engine on the render call
/// still returns the render error.
#[cfg(feature = "tala")]
#[test]
fn a_document_that_names_tala_falls_back_to_elk_when_tala_declines() {
    let renderer = renderer();
    let options = RenderOptions {
        id: Some("document".into()),
        ..Default::default()
    };
    // More nodes than TALA lays out: 10,001 ids of three letters stay within `maxTextSize`.
    let letters = || b'a'..=b'z';
    let ids = letters()
        .flat_map(|a| letters().flat_map(move |b| letters().map(move |c| [a, b, c])))
        .filter(|id| id != b"end")
        .take(10_001);
    let body = ids.fold(String::from("flowchart TB\n"), |mut body, id| {
        body.push_str(std::str::from_utf8(&id).unwrap());
        body.push('\n');
        body
    });
    let body = body.as_str();
    let front_matter = format!("---\nconfig:\n  layout: tala\n---\n{body}");
    let directive = format!("%%{{init: {{\"layout\": \"tala\"}}}}%%\n{body}");
    let unnamed = format!("---\nconfig:\n  layout: elk\n---\n{body}");
    let elk = renderer.render_with(&unnamed, &options).unwrap();
    for text in [&front_matter, &directive] {
        let error = renderer
            .render_with_engine(text, &options, LayoutEngine::Tala)
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "layout: TALA input exceeds its work limit"
        );
        assert!(renderer.render_with(text, &options).unwrap() == elk);
        assert!(
            ferrigura::render_with(text, &Value::empty_object(), &options).unwrap() == elk,
            "the shared renderer falls back as well"
        );
        let (svg, missing) = renderer.render_with_warnings(text, &options, None).unwrap();
        assert!(svg == elk);
        assert!(missing.is_empty());
    }
    // A failure outside TALA's layout stays an error.
    let broken = "---\nconfig:\n  layout: tala\n---\nflowchart TB\n  A[Open --> B\n";
    assert_eq!(
        renderer
            .render_with(broken, &options)
            .unwrap_err()
            .to_string(),
        renderer
            .render_with_engine(broken, &options, LayoutEngine::Tala)
            .unwrap_err()
            .to_string()
    );

    let site = Value::from(serde_json::json!({"layout": "tala"}));
    let site_renderer = Renderer::builder(&site).with_all().build();
    assert!(site_renderer.render_with(body, &options).unwrap() == elk);
    assert!(
        site_renderer
            .render_with_engine(body, &options, LayoutEngine::Tala)
            .is_err()
    );
}

/// Without the `tala` feature a document's `layout: tala` is laid out with ELK, as a name the build
/// does not run; only the render call's selection returns an error.
#[cfg(not(feature = "tala"))]
#[test]
fn a_document_that_names_tala_falls_back_to_elk_without_the_feature() {
    let renderer = renderer();
    let options = RenderOptions {
        id: Some("document".into()),
        ..Default::default()
    };
    let text = "---\nconfig:\n  layout: tala\n---\nflowchart TB\nA[Worker] -->|retry| A\n";
    assert_eq!(
        renderer.render_with(text, &options).unwrap(),
        renderer
            .render_with_engine(text, &options, LayoutEngine::Elk)
            .unwrap()
    );
}

#[cfg(feature = "tala")]
#[test]
fn feedback_loops_follow_the_declared_reading_direction() {
    use ferrigura::probes::with_flowchart_probe;
    use ferrigura_render::flowchart::pilot;

    let source = include_str!("../../../tools/tala-pilot/fixtures/delivery-cycle.mmd");
    for direction in ["LR", "RL", "TD", "TB", "BT"] {
        let text = source.replace("flowchart LR", &format!("flowchart {direction}"));
        let horizontal = matches!(direction, "LR" | "RL");
        let sign = if matches!(direction, "RL" | "BT") {
            -1.
        } else {
            1.
        };
        for folded in [true, false] {
            let layout = with_flowchart_probe(
                &text,
                &Value::empty_object(),
                &RenderOptions::default(),
                if folded {
                    pilot::tala_geometry
                } else {
                    pilot::elk_geometry
                },
            )
            .unwrap();
            let nodes = layout["nodes"].as_array().unwrap();
            let centers: Vec<_> = nodes
                .iter()
                .map(|node| {
                    let x = node["x"].as_f64().unwrap() + node["width"].as_f64().unwrap() / 2.;
                    let y = node["y"].as_f64().unwrap() + node["height"].as_f64().unwrap() / 2.;
                    if horizontal {
                        (sign * x, y)
                    } else {
                        (sign * y, x)
                    }
                })
                .collect();
            assert_eq!(nodes[0]["id"], "Plan");
            assert_eq!(centers.len(), 6);
            let aligned = |pair: &[(f64, f64)]| (pair[0].1 - pair[1].1).abs() <= 1.;
            let span = if folded { 3 } else { 6 };
            assert!(
                centers[..span]
                    .windows(2)
                    .all(|p| aligned(p) && p[0].0 < p[1].0),
                "{direction} folded={folded} {centers:?}"
            );
            if folded {
                assert!(
                    centers[3..]
                        .windows(2)
                        .all(|p| aligned(p) && p[0].0 > p[1].0)
                );
                assert!(centers[0].1 < centers[5].1);
                assert!((centers[0].0 - centers[5].0).abs() < 1.);
                let lengths: Vec<_> = layout["edges"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|e| e["points"].as_array().unwrap().len())
                    .collect();
                assert_eq!(lengths, [2, 2, 2, 2, 2, 2, 4]);
            }
        }
    }
}

// TALA lays out a subgraph's members in a scope of their own. Without a direction, that scope
// has no preferred direction, and wide shapes would stack across the declared one.
#[cfg(feature = "tala")]
#[test]
fn tala_keeps_the_declared_direction_inside_subgraphs() {
    use ferrigura::probes::with_flowchart_probe;
    use ferrigura_render::flowchart::pilot;

    let source = r#"flowchart LR
  subgraph intake [Intake]
    t@{ shape: tri, label: "Extract" } --> h@{ shape: hex, label: "Prepare" }
    h --> c@{ shape: cloud, label: "Queue" }
  end
  subgraph outer [Outer]
    subgraph inner [Inner]
      a["Extract it"] --> b["Prepare it"]
      b --> e["Queue it"]
    end
  end
  c -- batches --> a"#;
    for direction in ["LR", "RL", "TB", "BT"] {
        let text = source.replace("flowchart LR", &format!("flowchart {direction}"));
        let layout = with_flowchart_probe(
            &text,
            &Value::empty_object(),
            &RenderOptions::default(),
            pilot::tala_geometry,
        )
        .unwrap_or_else(|error| panic!("{direction}: {error}"));
        let center = |id: &str| {
            let node = layout["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|node| node["id"] == id)
                .unwrap_or_else(|| panic!("{direction}: no node {id}"));
            let x = node["x"].as_f64().unwrap() + node["width"].as_f64().unwrap() / 2.;
            let y = node["y"].as_f64().unwrap() + node["height"].as_f64().unwrap() / 2.;
            match direction {
                "LR" => (x, y),
                "RL" => (-x, y),
                "TB" => (y, x),
                _ => (-y, x),
            }
        };
        for (from, to) in [("t", "h"), ("h", "c"), ("a", "b"), ("b", "e")] {
            let ((along_from, across_from), (along_to, across_to)) = (center(from), center(to));
            let (along, across) = (along_to - along_from, (across_to - across_from).abs());
            assert!(
                along > 0. && across < along,
                "{direction}: {to} is not past {from} ({along} along, {across} across)"
            );
        }
    }
}

/// The top-left corner of a flowchart node's box in an SVG: its translation less half the size of
/// its first `rect`.
#[cfg(feature = "tala")]
fn node_corner(svg: &str, id: &str) -> (f64, f64) {
    let document = roxmltree::Document::parse(svg).unwrap();
    let marker = format!("-flowchart-{id}-");
    let node = document
        .descendants()
        .find(|node| {
            node.attribute("class")
                .is_some_and(|class| class.starts_with("node"))
                && node
                    .attribute("id")
                    .is_some_and(|value| value.contains(&marker))
        })
        .unwrap_or_else(|| panic!("node {id}"));
    let transform = node.attribute("transform").unwrap();
    let inner = transform
        .strip_prefix("translate(")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap();
    let (x, y) = inner.split_once(',').unwrap();
    let rect = node
        .descendants()
        .find(|child| child.has_tag_name("rect"))
        .unwrap();
    let size = |name| rect.attribute(name).unwrap().parse::<f64>().unwrap();
    (
        x.trim().parse::<f64>().unwrap() - size("width") / 2.0,
        y.trim().parse::<f64>().unwrap() - size("height") / 2.0,
    )
}

#[cfg(feature = "tala")]
#[test]
fn tala_keeps_pinned_nodes_at_their_pins() {
    let renderer = renderer();
    let text = include_str!("../../../e2e/diagrams/flowchart/nightly-check/layout-tala-pins.mmd");
    let svg = renderer
        .render_with_engine(text, &RenderOptions::default(), LayoutEngine::Tala)
        .unwrap();
    // A, B and G pinned in the text, D by `tala.pins`.
    for (id, corner) in [
        ("A", (0.0, 120.0)),
        ("B", (200.0, 0.0)),
        ("D", (420.0, 200.0)),
        ("G", (-160.0, 320.0)),
    ] {
        assert_eq!(node_corner(&svg, id), corner, "{id}");
    }
    // A node's own pin wins over the configured one; a pin that is not two integers pins nothing.
    let text = "---\nconfig:\n  tala:\n    pins:\n      A: { x: 300, y: 300 }\n      B: { x: 300, y: 0 }\n---\nflowchart LR\n  A@{ x: 0, y: 0 }\n  C@{ x: 1.5, y: 0 }\n  A --> B --> C\n";
    let svg = renderer
        .render_with_engine(text, &RenderOptions::default(), LayoutEngine::Tala)
        .unwrap();
    assert_eq!(node_corner(&svg, "A"), (0.0, 0.0));
    assert_eq!(node_corner(&svg, "B"), (300.0, 0.0));
    assert_ne!(node_corner(&svg, "C"), (1.5, 0.0));
}

#[cfg(feature = "tala")]
#[test]
fn automatic_layout_keeps_elk_for_a_diagram_with_pins() {
    let renderer = renderer();
    let source = include_str!("../../../tools/tala-pilot/fixtures/delivery-cycle.mmd");
    let text = format!("{source}\n  Plan@{{ x: 0, y: 0 }}\n");
    let options = RenderOptions {
        id: Some("pins".into()),
        ..Default::default()
    };
    assert!(
        renderer.render_with(&text, &options).unwrap()
            == renderer
                .render_with_engine(&text, &options, LayoutEngine::Elk)
                .unwrap()
    );
}

/// The shapes of every family that draws its label inside its outline: the rectangles, the round
/// shapes, the polygons, the cylinders and the documents.
const LABELED_SHAPES: &[&str] = &[
    "rect",
    "rounded",
    "stadium",
    "subroutine",
    "cyl",
    "circle",
    "dbl-circ",
    "diam",
    "hex",
    "lean-r",
    "lean-l",
    "trap-b",
    "trap-t",
    "doc",
    "docs",
    "lin-doc",
    "tag-doc",
    "notch-rect",
    "lin-rect",
    "div-rect",
    "win-pane",
    "st-rect",
    "tag-rect",
    "curv-trap",
    "delay",
    "h-cyl",
    "lin-cyl",
    "bow-rect",
    "notch-pent",
    "flag",
];

/// The shapes of [`LABELED_SHAPES`] whose outline takes the size of a node that has one, so that
/// the default rendering gives the edges of their busiest side room.
const SIZED_SHAPES: &[&str] = &[
    "rect",
    "rounded",
    "subroutine",
    "cyl",
    "hex",
    "lean-r",
    "lean-l",
    "trap-b",
    "trap-t",
    "tag-doc",
    "notch-rect",
    "curv-trap",
];

/// Labels with each feature a node label reads: decorations, sub- and superscripts, bold and
/// italic, character references, written breaks, and Markdown with a code span.
const HUB_LABELS: &[(&str, &str)] = &[
    (
        "",
        "<u>under</u> <s>strike</s><br/>H<sub>2</sub>O x<sup>2</sup> <b>bold</b>",
    ),
    ("", "<b>bold</b> and <i>italic</i> words<br/>on two lines"),
    ("", "AT#amp;T #lt;tag#gt;\\\\nnext line"),
    ("", "Prepare the data for the next step"),
    (
        "markdownAlwaysOn: true\n",
        "**bold** _italic_ and `code` span<br/>H<sub>2</sub>O",
    ),
];

/// The label of every node of `text` as the engine lays it out.
fn label_fits(text: &str, tala: bool) -> Vec<ferrigura_render::flowchart::pilot::LabelFit> {
    ferrigura::probes::with_flowchart_probe(
        text,
        &Value::empty_object(),
        &RenderOptions::default(),
        |input| ferrigura_render::flowchart::pilot::label_fits(input, tala),
    )
    .unwrap_or_else(|error| panic!("{error}\n{text}"))
}

// A node grows to give the edges of its busiest side room, with ELK and with TALA. A node that
// grows taller keeps the lines and the text width of its label without edges (the box of a label
// in a node with a width leaves out the minimum width, as `labelHelper` does); a node that grows
// wider may wrap its label at the room inside it into fewer lines. The outline holds the label and
// is at least as large as without edges, a shape that takes a size is as long as its busiest side
// needs, and no line breaks a word into single characters.
fn assert_hub_labels_keep_their_lines(tala: bool) {
    for (config, label) in HUB_LABELS {
        for look in ["neo", "classic"] {
            for direction in ["LR", "TB"] {
                for shape in LABELED_SHAPES {
                    // The hub's edges keep their own ports, so that it grows for them.
                    let front = if config.is_empty() {
                        format!(
                            "---\nconfig:\n  look: {look}\n  elk:\n    mergeEdges: false\n---\n"
                        )
                    } else {
                        format!(
                            "---\nconfig:\n  look: {look}\n  elk:\n    mergeEdges: false\n  flowchart:\n    {config}---\n"
                        )
                    };
                    let node = format!("H@{{ shape: {shape}, label: \"{label}\" }}");
                    let alone = format!("{front}flowchart {direction}\n{node}");
                    let mut hub = format!("{front}flowchart {direction}\n{node}\n");
                    for index in 0..3 {
                        hub.push_str(&format!("I{index}[In] --> H\n"));
                    }
                    for index in 0..9 {
                        hub.push_str(&format!("H --> O{index}[Out]\n"));
                    }
                    hub.push_str("H -->|label| L[Out]\n");
                    let find = |fits: Vec<ferrigura_render::flowchart::pilot::LabelFit>| {
                        fits.into_iter()
                            .find(|fit| fit.id == "H")
                            .expect("the hub's label")
                    };
                    let own = find(label_fits(&alone, tala));
                    let fit = find(label_fits(&hub, tala));
                    let case = format!("tala {tala}, {look} {direction} {shape}: {label}");
                    if direction == "LR" {
                        assert_eq!(fit.lines, own.lines, "{case}");
                        assert!(
                            (fit.text_width - own.text_width).abs() < 0.01,
                            "{case}: label {} wide, {} without edges",
                            fit.text_width,
                            own.text_width
                        );
                    } else {
                        assert!(
                            fit.lines.len() <= own.lines.len()
                                && fit.text_width >= own.text_width - 0.01,
                            "{case}: {:?} in place of {:?}",
                            fit.lines,
                            own.lines
                        );
                    }
                    let (outline, inner) = (fit.outline, fit.label);
                    assert!(
                        inner.x >= outline.x - 0.5
                            && inner.y >= outline.y - 0.5
                            && inner.x + inner.width <= outline.x + outline.width + 0.5
                            && inner.y + inner.height <= outline.y + outline.height + 0.5,
                        "{case}: label {inner:?} outside the outline {outline:?}"
                    );
                    // The sides along the busiest side and across it.
                    let sides = |width: f64, height: f64| {
                        if direction == "LR" {
                            (height, width)
                        } else {
                            (width, height)
                        }
                    };
                    let (along, across) = sides(outline.width, outline.height);
                    let (own_along, own_across) = sides(own.outline.width, own.outline.height);
                    // Not smaller than without edges, across only where the lines stay.
                    assert!(
                        along >= own_along - 0.5
                            && (fit.lines.len() < own.lines.len() || across >= own_across - 0.5),
                        "{case}: outline {outline:?} smaller than {:?} without edges",
                        own.outline
                    );
                    // Nine edges out: eight pitches of 20 and a margin of 24 at both ends, on a
                    // shape that takes a size.
                    assert!(
                        along >= 208.0 - 0.5 || !SIZED_SHAPES.contains(shape),
                        "{case}: busiest side {along} long"
                    );
                    for line in &fit.lines {
                        assert!(line.trim().chars().count() > 1, "{case}: line {line:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn elk_hubs_keep_the_lines_of_their_labels() {
    assert_hub_labels_keep_their_lines(false);
}

#[cfg(feature = "tala")]
#[test]
fn tala_hubs_keep_the_lines_of_their_labels() {
    assert_hub_labels_keep_their_lines(true);
}
