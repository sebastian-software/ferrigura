//! The warnings of a diagram: what its text sets without an effect on the drawing.

use ferrigura::{Error, RenderOptions, Renderer, Value, diagrams};
use serde_json::json;

fn renderer() -> Renderer {
    Renderer::new(&Value::empty_object())
}

/// The messages of a text's warnings.
fn warnings(text: &str) -> Vec<String> {
    let found = renderer().diagram_warnings(text);
    let found = found.unwrap_or_else(|error| panic!("{text}\n{error}"));
    found.iter().map(ToString::to_string).collect()
}

/// The drawing of a text under a fixed id, so that two texts can be compared.
fn svg(text: &str) -> String {
    let options = RenderOptions {
        id: Some("d".to_owned()),
        now: Some(0),
        ..RenderOptions::default()
    };
    renderer().render_with(text, &options).unwrap()
}

#[test]
fn a_text_that_is_drawn_as_written_has_no_warnings() {
    for text in [
        "flowchart LR\n  A[One] -->|label| B{Two}\n  click A \"https://example.com\" \"A tooltip\"\n  linkStyle 0 stroke:red\n  style A fill:#eee",
        "flowchart LR\n  A --> B\n  linkStyle default interpolate rounded",
        "flowchart LR\n  subgraph G\n    A --> B\n  end\n  G@{ algorithm: \"elk.layered\" }",
        "flowchart LR\n  subgraph G\n    A --> B\n  end\n  style G fill:#eee",
        "flowchart LR\n  style A fill:#eee\n  A --> B",
        "flowchart LR\n  A[One]\n  A@{ icon: \"\" }",
        "stateDiagram-v2\n  accTitle: hide empty description\n  accDescr: scale 3 width\n  [*] --> s",
        "stateDiagram-v2\n  accTitle: scale\n  state \"scale\" as s\n  [*] --> s",
        "classDiagram\n  A <|-- B\n  link A \"https://example.com\"",
        "erDiagram\n  A ||--o{ B : has",
        "mindmap\n  root\n    a",
        "sequenceDiagram\n  participant A\n  properties A: {\"icon\": \"https://example.com/a.png\"}\n  A->>B: x",
        "gantt\n  dateFormat YYYY-MM-DD\n  A : a, 2024-01-01, 3d\n  click a href \"https://example.com\"",
        "pie\n  \"a\" : 1",
        "xychart\n  bar [1, 2]",
        "quadrantChart\n  A: [0.1, 0.2]",
        "json\nclassDef a fill:#eee\nclass b a\nb@{ view: collapsed }\n{\"b\": {\"c\": 1}}",
        "yaml\nstyle b fill:#eee\nb@{ view: collapsed }\nb: &b\n  c: 1\nd: *b",
        "---\nconfig:\n  theme: dark\n  layout: elk\n  curve: rounded\n---\nflowchart LR\n  A --> B",
        "---\nconfig:\n  layout: tidy-tree\n---\nmindmap\n  root\n    a",
        "---\nconfig:\n  layout: elk\n  mindmap: {layout: tidy-tree}\n---\nmindmap\n  root\n    a",
        "%%{init: {\"theme\": \"base\", \"layout\": \"dagre\", \"curve\": \"basis\"}}%%\npie\n  \"a\" : 1",
    ] {
        assert_eq!(warnings(text), [""; 0], "{text}");
    }
}

/// Texts with a warning, and the same text without the line or the setting it is about. The two are
/// drawn alike, which is what the warning says.
#[test]
fn what_a_warning_names_does_not_change_the_drawing() {
    let front = |settings: &str, text: &str| format!("---\nconfig:\n  {settings}\n---\n{text}");
    let flowchart = "flowchart LR\n  A --> B\n  B --> C";
    let class = "classDiagram\n  A <|-- B";
    let state = "stateDiagram-v2\n  [*] --> A\n  state A {\n    B --> C\n  }";
    let er = "erDiagram\n  A ||--o{ B : has";
    let sequence = "sequenceDiagram\n  participant A\n  A->>B: x";
    let mindmap = "mindmap\n  root\n    a";
    let curve = "the curve \"basis\" has no effect: edges are drawn with rounded corners";
    let look = "the setting \"look\" has no effect in a diagram: only the host can set it";
    for (text, plain, expected) in [
        (
            format!("{flowchart}\n  linkStyle default interpolate basis"),
            flowchart,
            curve,
        ),
        (
            format!("{flowchart}\n  linkStyle 0 interpolate basis"),
            flowchart,
            curve,
        ),
        (front("curve: basis", flowchart), flowchart, curve),
        (
            front("flowchart: {curve: basis}", flowchart),
            flowchart,
            curve,
        ),
        (front("class: {curve: basis}", class), class, curve),
        (front("state: {curve: basis}", state), state, curve),
        (front("curve: basis", er), er, curve),
        (
            format!("{state}\n  scale 350 width"),
            state,
            "the statement \"scale\" has no effect",
        ),
        (
            "stateDiagram-v2\n  hide empty description\n  [*] --> A\n  state A {\n    B --> C\n  }"
                .to_owned(),
            state,
            "the statement \"hide empty description\" has no effect",
        ),
        (
            format!("{sequence}\n  properties A: {{\"icon\": \"@user\"}}"),
            sequence,
            "the icon \"@user\" of an actor is not drawn under the security level \"strict\"",
        ),
        (front("look: handDrawn", flowchart), flowchart, look),
        (
            front("theme: mine", flowchart),
            flowchart,
            "the theme \"mine\" is unknown and has no effect",
        ),
        (
            front("layout: dagre", class),
            class,
            "the layout \"dagre\" is not available: ferrigura uses another one",
        ),
        (
            front("layout: tala", er),
            er,
            "the layout \"tala\" is not available: ferrigura uses another one",
        ),
        (
            front("mindmap: {layout: tidy-tree}", mindmap),
            mindmap,
            "the setting \"mindmap.layout\" has no effect without a \"layout\" on the top level",
        ),
        (
            front("flowchart: {layout: tala}", flowchart),
            flowchart,
            "the setting \"flowchart.layout\" has no effect without a \"layout\" on the top level",
        ),
        (
            front("layout: dagre", mindmap),
            mindmap,
            "the layout \"dagre\" is not available: ferrigura uses another one",
        ),
    ] {
        assert_eq!(warnings(&text), [expected], "{text}");
        assert_eq!(svg(&text), svg(plain), "{text}");
    }
}

#[test]
fn a_click_callback_is_named_by_its_target() {
    let message =
        |id: &str| format!("the click callback of \"{id}\" has no effect: the SVG runs no script");
    for (text, ids) in [
        (
            "flowchart LR\n  A --> B\n  click A callback \"A tooltip\"\n  click B call run(1)\n  click B call run(2)",
            &["A", "B"][..],
        ),
        (
            "classDiagram\n  A <|-- B\n  callback B \"run\"\n  link A \"https://example.com\"",
            &["B"],
        ),
        (
            "classDiagram\n  callback A \"run\"\n  A <|-- B\n  click B call run()",
            &["A", "B"],
        ),
        (
            "gantt\n  dateFormat YYYY-MM-DD\n  A : a, 2024-01-01, 3d\n  B : b, 2024-01-02, 3d\n  click a call run()\n  click b href \"https://example.com\"",
            &["a"],
        ),
        (
            "gantt\n  dateFormat YYYY-MM-DD\n  A : a, 2024-01-01, 3d\n  B : b, 2024-01-02, 3d\n  click a call run() href \"https://example.com\"\n  click b href \"https://example.com\" call run()",
            &["a", "b"],
        ),
    ] {
        let expected: Vec<String> = ids.iter().map(|id| message(id)).collect();
        assert_eq!(warnings(text), expected, "{text}");
    }
}

#[test]
fn what_is_drawn_in_another_way_is_named() {
    for (text, expected) in [
        (
            "flowchart LR\n  A@{ icon: \"fa:user\", form: \"square\" }",
            "the icon \"fa:user\" is drawn as a placeholder: ferrigura has no icon packs",
        ),
        (
            "flowchart LR\n  A@{ icon: \"fa:user\", img: \"https://example.com/a.png\", w: 50, h: 50 }",
            "the icon \"fa:user\" has no effect: the node shows its image",
        ),
        (
            "flowchart LR\n  subgraph G\n    A --> B\n  end\n  G@{ algorithm: \"elk.force\" }",
            "the layout algorithm \"elk.force\" of a subgraph is not available: the subgraph is laid \
             out like the rest of the diagram",
        ),
        (
            "flowchart LR\n  A --> B\n  style C fill:red",
            "Style applied to unknown node \"C\". This may indicate a typo. The node will be created \
             automatically.",
        ),
        (
            "mindmap\n  root\n    a\n    ::icon(fa fa-book)",
            "the icon \"fa fa-book\" of a node is not drawn",
        ),
        (
            "---\nconfig:\n  theme: forest\n---\nflowchart LR\n  A --> B",
            "the theme \"forest\" is not available: ferrigura uses another one",
        ),
        (
            "erDiagram\n  A u--o{ B : has",
            "the parent end \"u\" of a relationship is drawn without a marker",
        ),
    ] {
        assert_eq!(warnings(text), [expected], "{text}");
    }
}

#[test]
fn each_warning_is_reported_once_and_the_settings_come_first() {
    let text = "---\nconfig:\n  look: handDrawn\n  flowchart: {htmlLabels: true, curve: basis}\n---\n\
                flowchart LR\n  A --> B --> C\n  linkStyle 0 interpolate basis\n  linkStyle 1 interpolate step";
    assert_eq!(
        warnings(text),
        [
            "the setting \"flowchart.htmlLabels\" has no effect in a diagram: only the host can set it",
            "the setting \"look\" has no effect in a diagram: only the host can set it",
            "the curve \"basis\" has no effect: edges are drawn with rounded corners",
            "the curve \"step\" has no effect: edges are drawn with rounded corners",
        ]
    );
}

#[test]
fn the_host_decides_what_has_an_effect() {
    let text =
        "sequenceDiagram\n  participant A\n  properties A: {\"icon\": \"@user\"}\n  A->>B: x";
    let site =
        Value::from(json!({ "securityLevel": "loose", "look": "handDrawn", "curve": "basis" }));
    // The security level lets the icon through, and the host's own settings are not the text's.
    assert_eq!(Renderer::new(&site).diagram_warnings(text).unwrap(), []);
}

#[test]
fn a_setting_that_the_host_keeps_to_itself_is_named_once() {
    let host = |secure: &[&str]| Renderer::new(&Value::from(json!({ "secure": secure })));
    let message = |path: &str| {
        format!("the setting {path:?} has no effect in a diagram: only the host can set it")
    };
    let text = "---\nconfig:\n  theme: forest\n  flowchart: {curve: basis, theme: neutral}\n---\n\
                flowchart LR\n  A --> B";
    let warnings = |renderer: Renderer| -> Vec<String> {
        let found = renderer.diagram_warnings(text).unwrap();
        found.iter().map(ToString::to_string).collect()
    };
    let curve = "the curve \"basis\" has no effect: edges are drawn with rounded corners";
    let theme =
        |name: &str| format!("the theme {name:?} is not available: ferrigura uses another one");
    assert_eq!(
        warnings(host(&["theme"])),
        [
            message("flowchart.theme"),
            message("theme"),
            curve.to_owned()
        ]
    );
    assert_eq!(
        warnings(host(&["flowchart"])),
        [message("flowchart"), theme("forest")]
    );
    assert_eq!(
        warnings(host(&[])),
        [theme("forest"), theme("neutral"), curve.to_owned()]
    );
}

#[test]
fn a_flowchart_can_name_tala_where_the_build_has_it() {
    let found = warnings("---\nconfig:\n  layout: tala\n---\nflowchart LR\n  A --> B");
    assert_eq!(found.is_empty(), cfg!(feature = "tala"), "{found:?}");
}

#[test]
fn the_errors_are_those_of_a_render() {
    let pie_only = Renderer::builder(&Value::empty_object())
        .with(diagrams::pie())
        .build();
    assert!(matches!(
        pie_only.diagram_warnings("flowchart LR\n  A --> B"),
        Err(Error::Unsupported(_))
    ));
    for text in [
        "flowchart LR\n  A -->",
        "not a diagram",
        "%%{init: {\"grid\": {\"placements\": {\"a\": {\"row\": 1.5}}}}}%%\npie\n  \"A\" : 1",
    ] {
        let result = renderer().diagram_warnings(text);
        assert!(matches!(result, Err(Error::Parse(_))), "{text}: {result:?}");
    }
    let limited = Renderer::new(&Value::from(json!({ "maxTextSize": 5 })));
    assert!(matches!(
        limited.diagram_warnings("flowchart LR\n  A --> B"),
        Err(Error::Options(_))
    ));
}
