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
        if shape == "diam" {
            let resized = outline.parent_element().unwrap();
            assert!(
                resized
                    .attribute("transform")
                    .unwrap()
                    .starts_with("matrix(")
            );
            assert!(resized.next_sibling_element().is_some_and(|label| {
                label.attribute("class") == Some("label")
                    && label
                        .attribute("transform")
                        .is_some_and(|transform| transform.starts_with("translate("))
            }));
        }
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
    let resized = stadium.first_element_child().unwrap();
    let numbers = |value: &str| {
        value
            .split([' ', ',', '(', ')'])
            .filter_map(|part| part.parse::<f64>().ok())
            .collect::<Vec<_>>()
    };
    let center = numbers(stadium.attribute("transform").unwrap());
    let matrix = numbers(resized.attribute("transform").unwrap());
    let outline = resized
        .descendants()
        .find(|node| node.has_tag_name("path"))
        .unwrap();
    let path = numbers(outline.attribute("d").unwrap().trim_start_matches('M'));
    let (left_cap, top) = (path[0], path[1]);
    let border = center[1] + matrix[5] + top * matrix[3];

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
    // Undo the layout transform to check the radius on the curved left end.
    let point = numbers(start);
    let x = (point[0] - center[0] - matrix[4]) / matrix[0];
    let y = (point[1] - center[1] - matrix[5]) / matrix[3];
    // The intersection uses chords of the sampled outline.
    assert!(x < left_cap && ((x - left_cap).hypot(y) - top.abs()).abs() < 0.05);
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
    // TALA's measured adapter has no trapezoid outline.
    let body = "flowchart TB\n  A[/Slope\\] --> B\n";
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
            "layout: TALA cannot lay out this measured graph"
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
