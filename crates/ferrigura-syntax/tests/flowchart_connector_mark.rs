//! ferrigura's own key `connector` (`docs/diagrams/flowchart.md#connectors`): on an edge it marks the
//! edge to be cut into connectors, with an optional text for its markers; on a node it makes the
//! node an airport, or keeps the automatic choice away from it.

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

#[test]
fn a_node_is_marked_as_an_airport_or_kept_from_one() {
    use ferrigura_model::flowchart::NodeConnector;
    let diagram = parse(
        "flowchart TD\n  A --> B\n  A@{ shape: cyl, label: \"Log sink\" }\n  A@{ connector: true }\n  B@{ connector: false }\n  C@{ connector: \" letter \" }\n  D@{ connector: 7 }\n  E@{ connector: true }\n  E@{ connector: null }\n  F@{ connector: [1] }\n",
    )
    .expect("parses");
    let marks: Vec<Option<NodeConnector>> = diagram
        .vertices
        .iter()
        .map(|vertex| vertex.connector.clone())
        .collect();
    assert_eq!(
        marks,
        [
            Some(NodeConnector::Flag(true)),
            Some(NodeConnector::Flag(false)),
            Some(NodeConnector::Text("letter".to_owned())),
            Some(NodeConnector::Text("7".to_owned())),
            None,
            None,
        ]
    );
    // The mark leaves the shape and the label as they were.
    assert_eq!(diagram.vertices[0].shape.as_deref(), Some("cyl"));
    assert_eq!(diagram.vertices[0].text, "Log sink");
    let json = serde_json::to_string(&diagram.vertices).expect("serializes");
    assert!(json.contains("\"connector\":true"), "{json}");
    assert!(json.contains("\"connector\":\"letter\""), "{json}");
    assert!(
        !serde_json::to_string(&diagram.vertices[5])
            .unwrap()
            .contains("connector")
    );
}

#[test]
fn a_mark_on_a_subgraph_stays_in_its_metadata() {
    let diagram = parse("flowchart TD\n  subgraph G\n    A\n  end\n  G@{ connector: true }\n")
        .expect("parses");
    assert!(diagram.subgraphs[0].metadata.contains_key("connector"));
    assert!(
        diagram
            .vertices
            .iter()
            .all(|vertex| vertex.connector.is_none())
    );
}
