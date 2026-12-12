use ferrigura::{LayoutEngine, RenderOptions, Renderer, Value};

fn renderer() -> Renderer {
    Renderer::builder(&Value::empty_object()).with_all().build()
}

#[test]
fn explicit_elk_preserves_the_output_with_a_supplied_id() {
    let renderer = renderer();
    let source = "---\nconfig:\n  layout: dagre\n---\nflowchart LR\nA --> B";
    for compat in [false, true] {
        let options = RenderOptions {
            compat,
            id: Some("example".to_owned()),
            ..RenderOptions::default()
        };
        assert_eq!(
            renderer
                .render_with_engine(source, &options, LayoutEngine::Elk)
                .unwrap(),
            renderer.render_with(source, &options).unwrap(),
        );
    }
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

    for (source, options, expected) in [
        (
            "gantt\n  title Plan",
            RenderOptions::default(),
            "only available for flowcharts",
        ),
        (
            source,
            RenderOptions {
                compat: true,
                ..options
            },
            "cannot be used with compatibility mode",
        ),
    ] {
        let error = renderer
            .render_with_engine(source, &options, LayoutEngine::Tala)
            .unwrap_err();
        assert!(error.to_string().contains(expected));
    }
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
    for compat in [false, true] {
        let options = RenderOptions {
            id: Some("example".into()),
            compat,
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
}

#[test]
fn unavailable_elk_phases_use_supported_strategies_in_both_modes() {
    let renderer = renderer();
    let source = |settings: &str| {
        format!(
            "---\nconfig:\n  layout: elk\n  elk: {{ {settings} }}\n---\nflowchart TD\nsubgraph S\nA --> B --> C --> A\nend\nC --> D"
        )
    };
    for compat in [false, true] {
        let options = RenderOptions {
            compat,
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
            assert_eq!(
                draw(requested),
                draw(fallback),
                "{requested}, compat={compat}"
            );
        }
    }
}
