//! The warnings of the parsers: what a text sets that the model does not keep, or that names
//! something the text does not define.

use ferrigura_syntax::preprocess::prepare;
use ferrigura_syntax::url::SecurityLevel;
use ferrigura_syntax::{class, flowchart, gantt, state};

fn of_flowchart(text: &str) -> Vec<String> {
    let parsed = flowchart::parse_with_warnings(text, flowchart::Options::default());
    parsed.unwrap_or_else(|error| panic!("{text}\n{error}")).1
}

fn of_class(text: &str) -> Vec<String> {
    let options = class::Options::default();
    let parsed = class::parse_prepared_with_warnings(&prepare(text).unwrap(), options);
    parsed.unwrap_or_else(|error| panic!("{text}\n{error}")).1
}

fn of_gantt(text: &str) -> Vec<String> {
    let prepared = prepare(text).unwrap();
    let options = gantt::Options { now: 0 };
    let strict = SecurityLevel::Strict;
    let parsed = gantt::parse_prepared_with_warnings_and_security(&prepared, options, strict);
    parsed.unwrap_or_else(|error| panic!("{text}\n{error}")).1
}

fn of_state(text: &str) -> Vec<String> {
    let parsed = state::parse_prepared_with_warnings(&prepare(text).unwrap());
    parsed.unwrap_or_else(|error| panic!("{text}\n{error}")).1
}

fn callback(id: &str) -> String {
    format!("the click callback of {id:?} has no effect: the SVG runs no script")
}

#[test]
fn a_style_warns_about_a_node_that_nothing_else_names() {
    let unknown = "Style applied to unknown node \"C\". This may indicate a typo. The node will be \
                   created automatically.";
    for text in [
        "flowchart LR\nA --> B\nstyle C fill:red",
        "flowchart LR\nstyle C fill:red\nstyle C stroke:red\nA --> B",
    ] {
        assert_eq!(of_flowchart(text), [unknown], "{text}");
    }
    for text in [
        "flowchart LR\nstyle C fill:red\nA --> C",
        "flowchart LR\nstyle C fill:red\nC@{ shape: circle }",
        "flowchart LR\nsubgraph C\nA --> B\nend\nstyle C fill:red",
        "flowchart LR\nstyle C fill:red\nsubgraph C\nA --> B\nend",
    ] {
        assert_eq!(of_flowchart(text), [""; 0], "{text}");
    }
}

#[test]
fn a_click_callback_is_named_also_beside_a_link() {
    assert_eq!(
        of_flowchart("flowchart LR\nA --> B\nclick A run\nclick B href \"https://example.com\""),
        [callback("A")]
    );
    assert_eq!(
        of_class(
            "classDiagram\ncallback A \"run\"\nA <|-- B\nclick B call run()\nlink C \"https://example.com\""
        ),
        [callback("A"), callback("B")]
    );
    let gantt = "gantt\ndateFormat YYYY-MM-DD\nA :a, 2024-01-01, 3d\nB :b, 2024-01-02, 3d";
    let link = "href \"https://example.com\"";
    for (click, expected) in [
        (format!("click a {link}"), vec![]),
        ("click a call run()".to_owned(), vec![callback("a")]),
        (format!("click a call run() {link}"), vec![callback("a")]),
        (format!("click a {link} call run(1)"), vec![callback("a")]),
        (
            "click a,b call run()".to_owned(),
            vec![callback("a"), callback("b")],
        ),
    ] {
        assert_eq!(of_gantt(&format!("{gantt}\n{click}")), expected, "{click}");
    }
}

#[test]
fn a_state_diagram_names_its_statements_without_an_effect() {
    assert_eq!(
        of_state("stateDiagram-v2\nscale 350 width\nHide empty description\nA --> B"),
        [
            "the statement \"scale\" has no effect",
            "the statement \"hide empty description\" has no effect"
        ]
    );
    // Other text that reads like a statement: accessibility texts, and states of a composite.
    for text in [
        "stateDiagram-v2\naccTitle: hide empty description\naccDescr: scale 3 width\nA --> B",
        "stateDiagram-v2\nstate A {\nscale --> B\n}",
    ] {
        assert_eq!(of_state(text), [""; 0], "{text}");
    }
}
