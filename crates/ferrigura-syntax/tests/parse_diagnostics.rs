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

/// The comment lines, the directives and the blank lines that the preprocessing takes out of a text
/// count for the position of an error.
#[test]
fn an_error_names_the_position_in_the_text_as_written() {
    for (header, line) in [
        ("flowchart LR", "A --> ]"),
        ("stateDiagram-v2", "state \"a\" as C {{"),
        ("classDiagram", "class A {{"),
        ("erDiagram", "A ||--o{ : owns"),
        ("sequenceDiagram", "A->>B->>C: words"),
        ("gantt", "accDescr { a } :"),
        ("mindmap", "root[\"a\"] extra"),
        ("xychart", "x-axis \"a\" [A,]"),
        ("quadrantChart", "point a: [0.1]"),
        ("pie", "\"a\" : b"),
    ] {
        let plain = parse(&format!("{header}\n{line}\n")).expect_err("the line is wrong");
        let column = plain.column;
        assert!(plain.line == 2 && column > 1, "{header}: {plain}");
        for (before, between, lines) in [
            ("", "%% a comment\n", 3),
            ("", "  %% one\n%% two\n", 4),
            ("\n\n", "", 4),
            ("%%{init: {\n}}%%\n%% a comment\n", "", 5),
            ("", "%%{init: {\n}}%%\n%% a comment\n", 5),
            ("---\ntitle: T\n---\n\n%% a comment\n", "%% two\n", 8),
        ] {
            let text = format!("{before}{header}\n{between}{line}\n");
            let error = parse(&text).expect_err("the line is wrong");
            assert_eq!(
                (error.line, error.column, error.message),
                (lines, column, plain.message.clone()),
                "{text}"
            );
        }
    }
    // A directive on the line of the error, and one after a character of more than one byte.
    assert_position("flowchart LR\n%%{init: {}}%%A --> ]\n", 2, 21);
    assert_position("flowchart LR\nä%%{init: {}}%% --> ]\n", 2, 21);
}

/// An error at the end of a text whose last line has no line break keeps its line.
#[test]
fn an_error_at_the_end_counts_the_lines_before_it() {
    let end = |text: &str| parse(text).expect_err("the text is not complete").line;
    assert_eq!(end("flowchart LR\nsubgraph A"), 3);
    assert_eq!(end("flowchart LR\n%% a comment\nsubgraph A"), 4);
    assert_eq!(end("%% a comment\nstateDiagram-v2\nstate A {"), 4);
}
