//! ferrigura's own edge key `connector` (`docs/diagrams/flowchart.md#connectors`): it marks an edge
//! to be cut into connectors, with an optional text for its markers.

use ferrigura_syntax::flowchart::parse;

#[test]
fn an_edge_is_marked_with_true_or_a_text_and_unmarked_with_false() {
    let diagram = parse(
        "flowchart TD\n  A e1@--> B\n  C e2@--> D\n  E e3@--> F\n  G e4@--> H\n  I e5@--> J\n  e1@{ connector: true }\n  e2@{ connector: \" R \" }\n  e3@{ connector: true }\n  e3@{ connector: false }\n  e4@{ connector: [1] }\n  e5@{ connector: 7 }\n",
    )
    .expect("parses");
    let marks: Vec<Option<&str>> = diagram
        .edges
        .iter()
        .map(|edge| edge.connector.as_deref())
        .collect();
    assert_eq!(marks, [Some(""), Some("R"), None, None, Some("7")]);
}

#[test]
fn an_unmarked_edge_keeps_the_canonical_json_as_it_was() {
    let diagram = parse("flowchart TD\n  A e1@--> B\n  e1@{ animate: true }\n").expect("parses");
    let json = serde_json::to_string(&diagram.edges[0]).expect("serializes");
    assert!(!json.contains("connector"), "{json}");
}
