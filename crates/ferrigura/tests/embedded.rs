//! The diagrams that the blocks of a flowchart or a state diagram embed, through the public entry
//! point (`docs/decisions/0029-embedded-diagrams.md`).

use ferrigura::{
    Animation, ColorScheme, DiagramType, Error, RenderOptions, Renderer, Value, diagrams,
};
use serde_json::json;

/// One text per diagram type, each drawable on its own.
const TEXTS: [(DiagramType, &str); 12] = [
    (
        DiagramType::Flowchart,
        "flowchart LR\n  A[One] -->|go| B{Two}",
    ),
    (
        DiagramType::State,
        "stateDiagram-v2\n  [*] --> A\n  state A {\n    B --> C\n  }",
    ),
    (
        DiagramType::Class,
        "classDiagram\n  class A {\n    +int total\n  }\n  A <|-- B",
    ),
    (
        DiagramType::Er,
        "erDiagram\n  A ||--o{ B : has\n  A {\n    string name\n  }",
    ),
    (DiagramType::Mindmap, "mindmap\n  root((Launch))\n    Docs"),
    (
        DiagramType::Sequence,
        "sequenceDiagram\n  A->>B: hi\n  B-->>A: hello",
    ),
    (
        DiagramType::Gantt,
        "gantt\n  dateFormat YYYY-MM-DD\n  A : a, 2024-01-01, 3d",
    ),
    (DiagramType::XyChart, "xychart\n  bar [1, 2]"),
    (DiagramType::Pie, "pie\n  \"a\" : 1\n  \"b\" : 2"),
    (DiagramType::QuadrantChart, "quadrantChart\n  A: [0.1, 0.2]"),
    (DiagramType::Json, "json\n{\"a\": [1, {\"b\": null}]}"),
    (DiagramType::Yaml, "yaml\na: &a\n  b: 1\nc: *a"),
];

fn renderer() -> Renderer {
    Renderer::new(&Value::empty_object())
}

fn site(settings: serde_json::Value) -> Renderer {
    Renderer::new(&Value::from(settings))
}

fn options(id: &str) -> RenderOptions {
    RenderOptions {
        id: Some(id.to_owned()),
        now: Some(0),
        ..RenderOptions::default()
    }
}

/// The drawing of `text` under the id `d`.
fn draw(renderer: &Renderer, text: &str) -> String {
    renderer
        .render_with(text, &options("d"))
        .unwrap_or_else(|error| panic!("{text}\n{error}"))
}

fn svg(text: &str) -> String {
    draw(&renderer(), text)
}

/// The error of `text`.
fn error(renderer: &Renderer, text: &str) -> String {
    match renderer.render_with(text, &options("d")) {
        Ok(_) => panic!("{text} is drawn"),
        Err(error) => error.to_string(),
    }
}

/// `head`, and after it a block with `body`, whose lines are indented.
fn block(head: &str, id: &str, body: &str) -> String {
    let body = body.replace('\n', "\n    ");
    format!("{head}\n  mermaid {id} {{\n    {body}\n  }}\n")
}

/// The part of `svg` after its root's start tag.
fn content(svg: &str) -> &str {
    svg.split_once('>').expect("a root").1
}

#[test]
fn a_block_holds_the_drawing_that_its_text_has_on_its_own() {
    for head in ["flowchart LR", "stateDiagram-v2"] {
        for (kind, text) in TEXTS {
            let host = svg(&block(head, "inner", text));
            let alone = renderer()
                .render_with(text, &options("d__inner"))
                .expect("renders");
            assert!(host.contains(content(&alone)), "{head}: {}", kind.name());
        }
    }
}

#[test]
fn a_host_keeps_its_rules_to_its_own_content() {
    let text = "flowchart LR\n  A --> x\n  classDef node fill:#f00\n  mermaid x {\n    flowchart LR\n      B --> C\n  }\n";
    for renderer in [renderer(), site(json!({"theme": "dark"}))] {
        for color_scheme in [ColorScheme::Light, ColorScheme::Auto] {
            let options = RenderOptions {
                color_scheme: Some(color_scheme),
                ..options("d")
            };
            let svg = renderer.render_with(text, &options).expect("renders");
            let (_, style) = svg.split_once("<style>").expect("a style sheet");
            let (style, _) = style.split_once("</style>").expect("a style sheet");
            // Below the root, the host selects only its own group and the panels.
            for (at, _) in style.match_indices("#d ") {
                assert!(style[at..].starts_with("#d .diagram-panel{"), "{style}");
            }
            assert!(style.contains("#d&gt;.host .node"), "{style}");
            assert_eq!(svg.matches("<g class=\"host\">").count(), 1);
            assert_eq!(svg.matches("<g class=\"diagram-block\">").count(), 1);
        }
    }
    let plain = svg("flowchart LR\n  A --> B");
    assert!(!plain.contains("class=\"host\""), "{plain}");
    assert!(!plain.contains("diagram-panel"), "{plain}");
}

#[test]
fn every_embedded_diagram_has_an_id_of_its_own() {
    let inner = block("flowchart LR", "c", "pie\n  \"x\" : 1");
    let host = svg(&block(
        &block("flowchart LR", "a-b", "pie\n  \"x\" : 1"),
        "a_b",
        inner.trim_end(),
    ));
    for id in ["d", "d__a_2d_b", "d__a_5f_b", "d__a_5f_b__c"] {
        assert_eq!(host.matches(&format!(" id=\"{id}\"")).count(), 1, "{id}");
    }
}

#[test]
fn no_two_elements_of_a_host_share_an_id() {
    let texts = [
        "flowchart LR\n  A[Label] --> B\n  subgraph S\n    C\n  end",
        "stateDiagram-v2\n  [*] --> A\n  A --> [*]\n  state S {\n    B --> C\n  }",
        "classDiagram\n  A <|-- B : is",
        "erDiagram\n  A ||--o{ B : has\n  A {\n    int id PK\n  }",
        "mindmap\n  root\n    A\n    B",
        "sequenceDiagram\n  actor A\n  participant B@{ \"type\": \"control\" }\n  participant C@{ \"type\": \"control\" }\n  participant D@{ \"type\": \"boundary\" }\n  participant E@{ \"type\": \"database\" }\n  participant F\n  link F: Home @ https://example.com\n  A->>B: hi\n  loop again\n    B-->>A: ho\n  end\n  C->>D: x\n  D->>E: y",
        "gantt\n  dateFormat YYYY-MM-DD\n  section S\n    A :a1, 2024-01-01, 2d\n    B :after a1, 2d",
        "xychart\n  x-axis [a, b]\n  bar [1, 2]",
        "pie\n  \"a\" : 1\n  \"b\" : 2",
        "quadrantChart\n  x-axis Low --> High\n  A: [0.3, 0.6]",
        "json\n{\"a\": {\"b\": [1, 2]}, \"c\": \"#f90\"}",
        "yaml\na: &a\n  b: [1, 2]\nc: *a",
    ];
    let renderer = site(serde_json::json!({ "sequence": { "mirrorActors": true } }));
    for text in texts {
        let host = block("flowchart LR", "x", text) + "  mermaid y {\n" + text + "\n  }\n";
        for drawn in [text, &host] {
            let mut seen = std::collections::HashSet::new();
            let drawn = draw(&renderer, drawn);
            for id in drawn.split(" id=\"").skip(1) {
                let id = id.split('"').next().unwrap_or_default();
                assert!(seen.insert(id), "{id:?} is there twice:\n{text}");
            }
        }
    }
}

#[test]
fn a_title_names_the_drawing_unless_the_diagram_has_one() {
    let host = |title: &str, body: &str| svg(&block("flowchart LR", &format!("x{title}"), body));
    let pie = "pie\n  \"a\" : 1";
    assert!(host("[\"A & B\"]", pie).contains(" aria-label=\"A &amp; B\""));
    assert!(host("[\"`Some **bold** text`\"]", pie).contains(" aria-label=\"Some bold text\""));
    assert!(!host("", pie).contains("aria-label="));
    let named = host("[\"Title\"]", "pie\n  accTitle: Shares\n  \"a\" : 1");
    assert!(!named.contains("aria-label="), "{named}");
    assert!(named.contains(" aria-labelledby=\""), "{named}");
}

#[test]
fn a_diagram_that_draws_nothing_leaves_its_panel_empty() {
    for (body, drawings) in [
        ("mindmap\n  %% nothing yet", 1),
        ("flowchart LR", 2),
        ("sequenceDiagram", 2),
        ("pie", 2),
    ] {
        let svg = svg(&block("flowchart LR", "x", body));
        assert_eq!(svg.matches("<svg ").count(), drawings, "{body}");
        assert_eq!(svg.matches("class=\"diagram-panel\"").count(), 1, "{body}");
    }
}

#[test]
fn a_folded_block_names_the_type_and_is_not_read() {
    let folded = |body: &str| {
        let text = block("flowchart LR", "x", body);
        svg(&format!("{text}  x@{{ view: collapsed }}\n"))
    };
    for (body, name) in [
        ("sequenceDiagram\n  ->> not a message", "SEQUENCE"),
        ("gitGraph\n  commit", "GIT GRAPH"),
        ("stateDiagram-v2\n  A -> B", "STATE"),
    ] {
        let svg = folded(body);
        // The words of a line are runs of their own.
        for word in name.split(' ') {
            assert!(svg.contains(word), "{svg}");
        }
        assert!(!svg.contains("class=\"diagram-panel\""), "{svg}");
    }
    // A folded block without a title shows its id, and one without a known type only that.
    let unknown = folded("somethingNew\n  a");
    assert!(unknown.contains("class=\"fold-marks\""), "{unknown}");
    assert!(unknown.contains(">x</"), "{unknown}");
    assert!(!unknown.contains("SOMETHING"), "{unknown}");
}

#[test]
fn an_error_in_a_block_names_the_line_of_the_whole_text() {
    let renderer = renderer();
    let no_type = "The `mermaid x` block must start with a diagram type, such as `sequenceDiagram` or `classDiagram`, after any blank lines, comments and front matter";
    for (text, expected) in [
        (
            "flowchart LR\n  A --> x\n  mermaid x {\n    sequenceDiagram\n      A->>B hi\n  }\n",
            "line 5, column 15: ".to_owned(),
        ),
        (
            "stateDiagram-v2\n  mermaid x {\n    flowchart LR\n      mermaid y {\n        pie\n          \"a\" : b\n      }\n  }\n",
            "line 6, column 17: ".to_owned(),
        ),
        // The lines that no parser sees count as well: comments, blank lines and directives.
        (
            "%% a comment\nflowchart LR\n  %% another\n  mermaid x {\n\n    flowchart LR\n    %% a comment\n    %%{init: {\n    }}%%\n    A --> ]\n  }\n",
            "line 10, column 11: ".to_owned(),
        ),
        (
            "flowchart LR\n\n  mermaid x {\n    hello world\n  }\n",
            format!("line 3, column 3: {no_type}; `hello` is not a diagram type."),
        ),
        (
            "flowchart LR\n  %%{wrap}%% A --> B; mermaid x {\n    hello\n  }\n",
            format!("line 2, column 23: {no_type}; `hello` is not a diagram type."),
        ),
        (
            "flowchart LR\n  mermaid x {\n  }\n",
            format!("line 2, column 3: {no_type}."),
        ),
        // A directive of more than one line on the opening line.
        (
            "flowchart LR\n  mermaid x { %%{init: {\n  \"theme\": \"dark\"\n}}%%\n    hello\n  }\n",
            format!("line 2, column 3: {no_type}; `hello` is not a diagram type."),
        ),
        (
            "flowchart LR\n  mermaid x { %%{init: {\n  \"theme\": \"dark\"\n}}%%\n    flowchart LR\n    A --> ]\n  }\n",
            "line 6, column 11: ".to_owned(),
        ),
    ] {
        let found = error(&renderer, text);
        assert!(found.contains(&expected), "{text}\n{found}");
        let warnings = renderer.diagram_warnings(text).unwrap_err().to_string();
        assert_eq!(warnings, found, "{text}");
    }
    let front = "flowchart LR\n  mermaid x {\n    ---\n    a: [\n    ---\n    pie\n  }\n";
    let found = error(&renderer, front);
    assert!(found.contains("line 5"), "{found}");
    // The settings of a block are read after the host, and its text after them.
    let settings = "flowchart LR\n  mermaid x {\n    %%{init: {\"grid\": {\"placements\": {\"a\": {\"row\": \"x\"}}}}}%%\n    pie\n  }\n";
    let found = error(&renderer, settings);
    assert!(found.starts_with("line 3, column 5: "), "{found}");
}

#[test]
fn the_warnings_of_a_text_that_does_not_parse_are_its_error() {
    let renderer = renderer();
    for host in ["flowchart LR\n  a b", "stateDiagram-v2\n  a --> --> b"] {
        let text = block(host, "x", "pie\n  \"a\" : 1");
        let found = error(&renderer, &text);
        assert!(found.starts_with("line 2, "), "{found}");
        for warnings in [
            renderer.diagram_warnings(&text).map(drop),
            renderer.config_warnings(&text).map(drop),
        ] {
            assert_eq!(warnings.unwrap_err().to_string(), found);
        }
    }
    let settings = "%%{init: {\"grid\": {\"placements\": {\"a\": {\"row\": \"x\"}}}}}%%\n";
    let text = format!(
        "{settings}{}",
        block("flowchart LR", "x", "pie\n  \"a\" : 1")
    );
    assert_eq!(
        renderer.config_warnings(&text).unwrap_err().to_string(),
        error(&renderer, &text)
    );
}

#[test]
fn blocks_of_types_that_are_not_drawn_are_listed_in_one_error() {
    let pie = "pie\n  \"a\" : 1";
    let text = block(
        &block(&block("flowchart LR", "a", "gitGraph\n  commit"), "b", pie),
        "c",
        "journey",
    );
    let all = renderer().render(&text).unwrap_err();
    assert!(matches!(all, Error::Unsupported(_)), "{all:?}");
    assert_eq!(
        all.to_string(),
        "cannot draw the embedded diagrams `a` (Git graph) and `c` (user journey): this renderer draws flowchart, state, class, ER, mindmap, sequence, gantt, JSON, YAML, XY chart, pie and quadrant chart diagrams"
    );
    let few = Renderer::builder(&Value::empty_object())
        .with(diagrams::flowchart())
        .build();
    assert_eq!(
        few.render(&text).unwrap_err().to_string(),
        "cannot draw the embedded diagrams `a` (Git graph), `b` (pie) and `c` (user journey): this renderer draws flowchart diagrams"
    );
    assert_eq!(
        error(&few, &block("flowchart LR", "p", pie)),
        "cannot draw the embedded diagram `p` (pie): this renderer draws flowchart diagrams"
    );
    // The host of a block in a block passes the error on as it is.
    let inner = block("flowchart LR", "p", pie);
    let nested = block("flowchart LR", "x", inner.trim_end());
    assert_eq!(error(&few, &nested), error(&few, &inner));
}

#[test]
fn blocks_nest_four_deep() {
    let nested = |depth: usize| {
        (0..depth).fold("pie\n  \"a\" : 1".to_owned(), |body, level| {
            let host = block("flowchart LR", &format!("b{level}"), &body);
            host.trim_end().to_owned()
        })
    };
    assert_eq!(svg(&nested(4)).matches("<svg ").count(), 5);
    let found = error(&renderer(), &nested(5));
    assert!(
        found.contains("line 10, ")
            && found.ends_with("The `mermaid b0` block is nested more than 4 deep."),
        "{found}"
    );
    // The limit holds for a folded block as well.
    let folded = nested(5).replacen("mermaid b0 {", "b0@{ view: collapsed }\n  mermaid b0 {", 1);
    let found = error(&renderer(), &folded);
    assert!(found.ends_with("nested more than 4 deep."), "{found}");
}

#[test]
fn the_edge_limit_counts_the_whole_text() {
    let chart = "flowchart LR\n  A --> B";
    let two = block(
        &block("flowchart LR\n  A --> x", "x", chart),
        "y",
        "pie\n  \"a\" : 1",
    );
    let three = block(&two, "z", chart);
    let limited = site(json!({"maxEdges": 2}));
    draw(&limited, &two);
    let found = error(&limited, &three);
    assert!(
        found.ends_with("Edge limit exceeded. 3 edges found in the diagram and its embedded diagrams, but the limit is 2. Only the host can raise maxEdges."),
        "{found}"
    );
    assert_eq!(
        limited.diagram_warnings(&three).unwrap_err().to_string(),
        found
    );
}

#[test]
fn an_embedded_diagram_takes_the_configuration_of_its_host() {
    let sequence = "sequenceDiagram\n  A->>B: hi";
    let actors = |svg: &str| svg.matches("actor-bottom").count();
    let mirrored = "%%{init: {\"sequence\": {\"mirrorActors\": true}}}%%";
    let own = |directive: &str| block("flowchart LR", "x", &format!("{directive}\n{sequence}"));
    // The sections of the site, of the host and of the block all reach it, the block's last.
    let plain = block("flowchart LR", "x", sequence);
    assert_eq!(actors(&svg(&plain)), 0);
    let on = site(json!({"sequence": {"mirrorActors": true}}));
    assert_ne!(actors(&draw(&on, &plain)), 0);
    assert_ne!(actors(&svg(&format!("{mirrored}\n{plain}"))), 0);
    assert_ne!(actors(&svg(&own(mirrored))), 0);
    assert_eq!(
        actors(&draw(&on, &own(&mirrored.replace("true", "false")))),
        0
    );
    // A key that the site protects stays protected.
    let secure = site(json!({"secure": ["mirrorActors"]}));
    assert_eq!(actors(&draw(&secure, &own(mirrored))), 0);
}

#[test]
fn an_embedded_diagram_cannot_change_the_theme() {
    let sequence = "sequenceDiagram\n  A->>B: hi";
    let front = |settings: &str| format!("---\nconfig: {settings}\n---\n{sequence}");
    let plain = block("flowchart LR", "x", sequence);
    for settings in [
        "{theme: dark}",
        "{sequence: {theme: dark}}",
        "{look: classic}",
    ] {
        let text = block("flowchart LR", "x", &front(settings));
        assert_eq!(svg(&text), svg(&plain), "{settings}");
    }
    let found = renderer()
        .diagram_warnings(&block(
            "flowchart LR",
            "x",
            &front("{theme: dark, sequence: {theme: dark, mirrorActors: true}, layout: tala}"),
        ))
        .expect("parses");
    let found: Vec<String> = found.iter().map(ToString::to_string).collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("an embedded diagram can set only diagram sections")
            && found[0].contains("`theme`")
            && found[0].contains("`sequence.theme`")
            && found[0].contains("`layout`")
            && !found[0].contains("mirrorActors"),
        "{found:?}"
    );
    // The host's theme reaches the blocks, also the one of its own section.
    let dark = draw(&site(json!({"theme": "dark"})), &plain);
    assert_ne!(dark, svg(&plain));
    for settings in ["{theme: dark}", "{flowchart: {theme: dark}}"] {
        let text = format!("---\nconfig: {settings}\n---\n{plain}");
        assert_eq!(svg(&text), dark, "{settings}");
    }
}

#[test]
fn the_panel_takes_the_background_of_the_theme_unless_embed_bkg_is_set() {
    let text = block("flowchart LR", "x", "pie\n  \"a\" : 1");
    let panels = |renderer: &Renderer, color_scheme: ColorScheme| -> Vec<String> {
        let options = RenderOptions {
            color_scheme: Some(color_scheme),
            ..options("d")
        };
        let svg = renderer.render_with(&text, &options).expect("renders");
        svg.split("--diagramPanel:")
            .skip(1)
            .map(|rest| rest.split_once(';').expect("a value").0.to_owned())
            .collect()
    };
    let light = panels(&renderer(), ColorScheme::Light);
    let dark = panels(&renderer(), ColorScheme::Dark);
    assert_eq!((light.len(), dark.len()), (1, 1));
    assert_ne!(light, dark);
    let both = panels(&renderer(), ColorScheme::Auto);
    assert_eq!(both, [format!("light-dark({},{})", light[0], dark[0])]);
    let pink = site(json!({"themeVariables": {"embedBkg": "#ffeeee"}}));
    assert_eq!(panels(&pink, ColorScheme::Light), ["#ffeeee"]);
}

#[test]
fn warnings_and_wrong_types_are_reported_for_the_embedded_diagrams_too() {
    let renderer = renderer();
    let messages = |text: &str| -> Vec<String> {
        let found = renderer.diagram_warnings(text).expect("parses");
        found.iter().map(ToString::to_string).collect()
    };
    let click = "flowchart LR\n  A --> B\n  click A call go()";
    let alone = messages(click);
    assert_eq!(alone.len(), 1);
    let inner = block("stateDiagram-v2", "y", click);
    assert_eq!(
        messages(&block("flowchart LR", "x", inner.trim_end())),
        alone
    );

    let types = |text: &str| -> Vec<String> {
        let found = renderer.config_warnings(text).expect("parses");
        found.into_iter().map(|warning| warning.path).collect()
    };
    let sequence = "sequenceDiagram\n  A->>B: hi";
    let wrong = "%%{init: {\"sequence\": {\"width\": \"wide\"}}}%%";
    let alone = types(&format!("{wrong}\n{sequence}"));
    assert_eq!(alone.len(), 1);
    let own = block("flowchart LR", "x", &format!("{wrong}\n{sequence}"));
    assert_eq!(types(&own), alone);
    let host = format!("{wrong}\n{}", block("flowchart LR", "x", sequence));
    assert_eq!(types(&host), alone);
    // What the host and its blocks share is reported once.
    let wrong = "%%{init: {\"flowchart\": {\"nodeSpacing\": \"wide\"}}}%%";
    let chart = "flowchart LR\n  A --> B";
    let both = block(&block(chart, "x", chart), "y", chart);
    assert_eq!(
        types(&format!("{wrong}\n{both}")),
        ["flowchart.nodeSpacing"]
    );
}

#[test]
fn a_link_on_a_block_holds_the_drawing_unless_that_has_links() {
    let linked = |body: &str| {
        let text = block("flowchart LR", "x", body);
        let svg = svg(&format!("{text}  click x \"https://example.com/host\"\n"));
        let (before, _) = svg
            .split_once("<g class=\"diagram-block\">")
            .expect("a block");
        // The link around the frame closes before the drawing, and another may open for it.
        before.matches("<a ").count() - before.matches("</a>").count()
    };
    assert_eq!(linked("flowchart LR\n  A --> B"), 1);
    assert_eq!(
        linked("flowchart LR\n  A --> B\n  click A \"https://example.com/inner\""),
        0
    );
}

#[test]
fn a_block_appears_with_its_node_and_is_not_animated_itself() {
    let text = block("flowchart LR\n  A --> x", "x", "flowchart LR\n  B --> C");
    let still = svg(&text);
    let animated = renderer()
        .render_with(
            &text,
            &RenderOptions {
                animation: Some(Animation::default()),
                ..options("d")
            },
        )
        .expect("renders");
    let inner = |svg: &str| {
        let (_, drawing) = svg
            .split_once("<g class=\"diagram-block\">")
            .expect("a block");
        let (drawing, _) = drawing.split_once("</svg>").expect("a drawing");
        drawing.to_owned()
    };
    assert_eq!(inner(&animated), inner(&still));
    assert_ne!(animated, still);
    let (before, _) = animated
        .split_once("<g class=\"diagram-block\">")
        .expect("a block");
    assert!(before.ends_with("\">"), "{before}");
}

#[cfg(feature = "tala")]
#[test]
fn an_engine_is_passed_on_to_the_types_that_have_it() {
    let text = block(
        &block("flowchart LR\n  A --> x", "x", "flowchart LR\n  B --> C"),
        "y",
        "classDiagram\n  A <|-- B",
    );
    let tala = |text: &str, id: &str| {
        renderer()
            .render_with_engine(text, &options(id), ferrigura::LayoutEngine::Tala)
            .expect("renders")
    };
    let host = tala(&text, "d");
    let flowchart = tala("flowchart LR\n  B --> C", "d__x");
    assert!(host.contains(content(&flowchart)));
    let class = renderer()
        .render_with("classDiagram\n  A <|-- B", &options("d__y"))
        .expect("renders");
    assert!(host.contains(content(&class)));
}
