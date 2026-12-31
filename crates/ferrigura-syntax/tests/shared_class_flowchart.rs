//! Integration tests covering the crate's top-level dispatch, config directives, common header
//! conversions, and the class and flowchart parsers.

use ferrigura_model::value::Value;
use ferrigura_syntax::{
    Diagram, DiagramType, class, config, detect, detect_unsupported, flowchart, parse,
    prepare_and_detect, preprocess, requests_elk, url::SecurityLevel,
};

fn obj(pairs: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let mut map = ferrigura_model::value::Value::Object(Default::default());
    if let Value::Object(ref mut m) = map {
        for (k, v) in pairs {
            m.insert(k.to_owned(), v);
        }
    }
    map
}

#[test]
fn top_level_detect_dispatch_names_and_elk_detection() {
    // Exercise name() and config_key() on every supported DiagramType.
    let expected = [
        (DiagramType::Flowchart, "flowchart", "flowchart"),
        (DiagramType::Sequence, "sequence", "sequence"),
        (DiagramType::Class, "class", "class"),
        (DiagramType::State, "state", "state"),
        (DiagramType::Er, "ER", "er"),
        (DiagramType::Gantt, "gantt", "gantt"),
        (DiagramType::Mindmap, "mindmap", "mindmap"),
        (DiagramType::XyChart, "XY chart", "xyChart"),
        (DiagramType::Pie, "pie", "pie"),
        (
            DiagramType::QuadrantChart,
            "quadrant chart",
            "quadrantChart",
        ),
        (DiagramType::Json, "JSON", "json"),
        (DiagramType::Yaml, "YAML", "json"),
    ];
    assert_eq!(DiagramType::ALL.len(), expected.len());
    for (kind, name, key) in expected {
        assert_eq!(kind.name(), name);
        assert_eq!(kind.config_key(), key);
    }

    // Exercise detect(), prepare_and_detect(), parse(), and skip_hidden_prefix (leading directive
    // + comment + front matter after comment) across all diagram types.
    let samples: &[(&str, DiagramType)] = &[
        (
            "%%{init: {'theme': 'base'}}%%\n%% lead comment\nflowchart TD\n  A --> B\n",
            DiagramType::Flowchart,
        ),
        ("graph LR\n  A --> B\n", DiagramType::Flowchart),
        (
            "sequenceDiagram\n  Alice->>Bob: Hi\n",
            DiagramType::Sequence,
        ),
        ("classDiagram\n  class A\n", DiagramType::Class),
        ("stateDiagram-v2\n  A --> B\n", DiagramType::State),
        ("erDiagram\n  A ||--o{ B : has\n", DiagramType::Er),
        (
            "gantt\n  section S\n  Task :a1, 2024-01-01, 2d\n",
            DiagramType::Gantt,
        ),
        ("mindmap\n  root\n    child\n", DiagramType::Mindmap),
        (
            "xychart-beta\n  x-axis [a, b]\n  bar [1, 2]\n",
            DiagramType::XyChart,
        ),
        (
            "pie\n  \"a\\b\\f\\n\\r\\t\\v\\0\\\\\" : 5\n",
            DiagramType::Pie,
        ),
        (
            "quadrantChart\n  x-axis Low --> High\n  y-axis Low --> High\n  A: [0.2, 0.8]\n",
            DiagramType::QuadrantChart,
        ),
        ("json\n{\"a\": [1, {\"b\": null}]}\n", DiagramType::Json),
        ("yaml\na: &a [1, {b: ~}]\nc: *a\n", DiagramType::Yaml),
    ];
    for (src, kind) in samples {
        assert_eq!(detect(src), Some(*kind), "detect failed for {src}");
        let parsed = parse(src).expect("parse sample");
        let parsed_kind = match parsed {
            Diagram::Pie(_) => DiagramType::Pie,
            Diagram::Flowchart(_) => DiagramType::Flowchart,
            Diagram::Er(_) => DiagramType::Er,
            Diagram::Class(_) => DiagramType::Class,
            Diagram::Sequence(_) => DiagramType::Sequence,
            Diagram::State(_) => DiagramType::State,
            Diagram::Gantt(_) => DiagramType::Gantt,
            Diagram::Mindmap(_) => DiagramType::Mindmap,
            Diagram::XyChart(_) => DiagramType::XyChart,
            Diagram::QuadrantChart(_) => DiagramType::QuadrantChart,
            Diagram::Json(_) => DiagramType::Json,
            Diagram::Yaml(_) => DiagramType::Yaml,
        };
        assert_eq!(parsed_kind, *kind);
    }

    // Leading comments/directives before header exercise skip_hidden_prefix paths.
    let prefixed =
        "%%{init: {'theme': 'dark'}}%%\n%% comment 1\n%% comment 2\nflowchart-elk TD\n  A --> B\n";
    let (prepared, kind) = prepare_and_detect(prefixed).expect("prepare_and_detect");
    assert_eq!(kind, DiagramType::Flowchart);
    assert!(requests_elk(&prepared));

    let regular = preprocess::prepare("flowchart TD\n  A --> B\n").expect("prepare regular");
    assert!(!requests_elk(&regular));

    // Unknown and unsupported headers.
    assert_eq!(detect("notADiagram\n  foo\n"), None);
    assert!(prepare_and_detect("notADiagram\n").is_err());
    assert!(detect_unsupported("sankey-beta\nA,B,1\n").is_some());
    assert!(detect_unsupported("gitGraph\n  commit\n").is_some());
    assert_eq!(detect_unsupported("notADiagram\n"), None);

    // Config directives: unrecognized diagram type with init directive errors; truthy variants.
    assert!(config::read("%%{init: {'theme': 'dark'}}%%\nnotADiagram\n").is_err());
    for src in [
        "%%{init: false}%%\nflowchart TD\nA-->B\n",
        "%%{init: 0}%%\nflowchart TD\nA-->B\n",
        "%%{init: \"\"}%%\nflowchart TD\nA-->B\n",
        "%%{init: null}%%\nflowchart TD\nA-->B\n",
        "%%{init: [1]}%%\nflowchart TD\nA-->B\n",
    ] {
        assert!(config::read(src).is_ok(), "config::read failed for {src}");
    }

    // Pie lexer YAML block & directive fence edge cases (empty YAML block, CRLF, trailing text
    // after }%%, unclosed YAML block).
    let pie_crlf =
        "---\r\n---\r\n%%{init: {'theme': 'base'}}%%\r\npie title My Pie\r\n  \"A\" : 1\r\n";
    ferrigura_syntax::pie::parse(pie_crlf).expect("pie crlf");
    let pie_non_boundary = "%%{not-a-boundary}%%x\npie\n  \"A\" : 1\n";
    ferrigura_syntax::pie::parse(pie_non_boundary).expect("pie non-boundary");
    assert!(ferrigura_syntax::pie::parse("---\nunclosed\npie\n  \"A\" : 1\n").is_err());
}

#[test]
fn class_options_members_namespaces_lollipops_and_sanitization() {
    // Options::from_config across top-level htmlLabels, flowchart.htmlLabels, arrays, bool/num/str.
    let opts = class::Options::from_config(&obj([
        ("htmlLabels", Value::Bool(false)),
        ("securityLevel", Value::String("loose".to_owned())),
    ]));
    assert!(!opts.html_labels);
    assert_eq!(opts.security_level, SecurityLevel::Loose);

    let outer = obj([(
        "flowchart",
        obj([(
            "htmlLabels",
            Value::Array(vec![Value::String(" 0 ".to_owned())]),
        )]),
    )]);
    assert!(!class::Options::from_config(&outer).html_labels);

    assert!(!class::Options::from_config(&obj([("htmlLabels", Value::Number(0.0))])).html_labels);
    assert!(
        class::Options::from_config(&obj([(
            "htmlLabels",
            Value::Array(vec![Value::Bool(false), Value::Bool(false)]),
        )]))
        .html_labels
    );
    assert!(
        !class::Options::from_config(&obj([("htmlLabels", Value::String("NULL".to_owned()),)]))
            .html_labels
    );
    assert!(class::Options::from_config(&obj([("htmlLabels", obj([]))])).html_labels);

    // class::class_member helper (valid method, valid attribute, invalid method with no `(`).
    let method = class::class_member("+compute(x: int) bool*", true).expect("valid method");
    assert_eq!(method.id, "compute");
    let attr = class::class_member("-int count$", false).expect("valid attr");
    assert_eq!(attr.id, "int count");
    assert!(class::class_member("broken)", true).is_none());

    // Front matter title + SecurityLevel::Other (exercises break_to_placeholder & break_len
    // with <br>, </br>, <br />, and non-br `<tag>`) + html_labels: false + loose mode.
    let src = "\
---
title: Class Coverage
---
classDiagram
  direction RL
  namespace Core {
    class 123Class {
      +String field
      +run() void
    }
    note for 123Class \"Line1<br>Line2</br>Line3<br /><b>x=1</b>\"
  }
  IfaceA ()-- 123Class : provides
  123Class --() IfaceB : requires
  class Generic~T~
  class Generic[\"Line1<br>Line2</br>Line3<br /><b>x=1</b>\"]
  callback 123Class \"onClick\" \"cb tip\"
  link 123Class \"https://example.org\" \"link tip\" _blank
  style 123Class fill:#f00,stroke:#000
  cssClass \"123Class\" highlight
  click 123Class href \"https://example.com\" \"tip\" _blank
";
    let diag = class::parse_with(
        src,
        class::Options {
            html_labels: true,
            security_level: SecurityLevel::Other,
        },
    )
    .expect("parse class with SecurityLevel::Other");
    assert_eq!(diag.title, "Class Coverage");
    assert_eq!(diag.interfaces.len(), 2);
    assert_eq!(diag.namespaces.len(), 1);
    assert_eq!(diag.namespaces[0].notes.len(), 1);

    let diag_no_html = class::parse_with(
        src,
        class::Options {
            html_labels: false,
            security_level: SecurityLevel::Strict,
        },
    )
    .expect("parse class with html_labels: false");
    assert_eq!(diag_no_html.interfaces.len(), 2);

    let diag_loose = class::parse_with(
        src,
        class::Options {
            html_labels: true,
            security_level: SecurityLevel::Loose,
        },
    )
    .expect("parse class with loose security");
    assert_eq!(diag_loose.interfaces.len(), 2);

    // Error paths: setting label / click / annotation on missing class or bad syntax.
    assert!(class::parse("classDiagram\n  class A {\n").is_err());
    assert!(class::parse("classDiagram\n  note for Missing").is_err());
    let _ = class::parse("classDiagram\n  <<interface>> Missing\n");
    let _ = class::parse("classDiagram\n  Missing : +field\n");
}

#[test]
fn flowchart_anonymous_subgraphs_shape_metadata_and_prepared_apis() {
    // Anonymous subgraph, vertex/edge @{ ... } metadata covering all YAML truthy/js_number/labelType
    // branches, icon/img blank-label clearing, and FlowchartError Display.
    let src = "\
flowchart TD
  subgraph sg1
    A@{ shape: rect, icon: \"fa:user\", form: \"rounded\", pos: \"b\", constraint: \"on\", w: \"40\", h: 30, label: \"\", labelType: \"text\", gridRow: 1 }
    B@{ shape: rect, img: \"https://example.com/a.png\", label: \"   \", labelType: \"string\", w: true, h: [1] }
    B2@{ shape: rect, img: \"https://example.com/b.png\" }
    C@{ shape: rect, label: \"explicit\", labelType: \"markdown\", w: \"\", h: null }
    D@{ shape: false, label: 123, icon: null, img: false }
    A e1@--> B
    e1@{ animate: true, animation: fast, curve: linear }
    B e2@--> C
    e2@{ animate: null, animation: null, curve: null }
    C --> D
  end
";
    let prepared = preprocess::prepare(src).expect("prepare flowchart");
    let diag = flowchart::parse_prepared(&prepared, flowchart::Options::default())
        .expect("parse_prepared");
    assert_eq!(diag.subgraphs.len(), 1);
    assert_eq!(diag.vertices.len(), 5);
    assert_eq!(diag.vertices[0].text, "");
    assert_eq!(diag.vertices[1].text, "   ");
    assert_eq!(diag.vertices[2].text, "");
    assert_eq!(diag.vertices[0].asset_width, Some(40.0));
    assert_eq!(diag.vertices[0].asset_height, Some(30.0));

    let diag_loose = flowchart::parse_prepared_with_security(
        &prepared,
        flowchart::Options::default(),
        SecurityLevel::Loose,
    )
    .expect("parse_prepared_with_security");
    assert_eq!(diag_loose.edges.len(), 3);

    // Empty accTitle / accDescr at EOF hits flowchart::scanner's empty value token handling.
    assert!(flowchart::parse("flowchart TD\n  accTitle:").is_ok());
    assert!(flowchart::parse("flowchart TD\n  accDescr:").is_ok());

    // Invalid shape metadata errors + FlowchartError Display impl.
    for bad in [
        "flowchart TD\n  A@{ shape: 123 }\n",
        "flowchart TD\n  A@{ shape: Bad_Shape }\n",
        "flowchart TD\n  A@{ shape: unknownshape }\n",
        "flowchart TD\n  subgraph {\n",
    ] {
        let err = flowchart::parse(bad).unwrap_err();
        assert!(!err.to_string().is_empty());
    }
}
