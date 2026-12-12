use ferrigura_syntax::parse;

fn assert_position(text: &str, line: usize, column: usize) {
    let error = parse(text).expect_err("the diagram should fail to parse");
    assert_eq!((error.line, error.column), (line, column), "{error}");
}

#[test]
fn flowchart_remaps_entities_after_collapsed_blank_lines() {
    assert_position(
        "---\ntitle: Plan\n---\nflowchart LR\nA{other} \t\n \n\nB[\"😀 #quot;hi#quot;\"] --> C -> D\n",
        8,
        29,
    );
}

#[test]
fn state_remaps_an_unrecognized_token_after_entities() {
    assert_position("stateDiagram-v2\nstate \"#quot;#quot;\" as C {{\n", 2, 28);
}

#[test]
fn er_remaps_a_missing_entity_name_after_encoded_text() {
    assert_position("erDiagram\n\"A #quot;\" ||--o{ : owns\n", 2, 19);
}

#[test]
fn sequence_remaps_entities_after_front_matter_and_a_leading_blank_line() {
    assert_position(
        "---\ntitle: Example\n---\n\nsequenceDiagram\nA->>B#quot; ->> C: words\n",
        6,
        13,
    );
}

#[test]
fn gantt_remaps_an_unexpected_token_after_an_encoded_description() {
    assert_position("gantt\naccDescr { #quot; } :\n", 2, 21);
}

#[test]
fn mindmap_remaps_the_end_of_a_node_with_an_encoded_label() {
    assert_position("mindmap\n  root[\"#quot;\"] extra\n", 2, 17);
}

#[test]
fn xychart_remaps_a_missing_category_after_an_encoded_axis_title() {
    assert_position("xychart\nx-axis \"#quot;\" [A,]\n", 2, 20);
}

#[test]
fn quadrant_chart_remaps_a_missing_coordinate_after_an_encoded_label() {
    assert_position("quadrantChart\npoint #quot;#quot;: [0.1]\n", 2, 25);
}
