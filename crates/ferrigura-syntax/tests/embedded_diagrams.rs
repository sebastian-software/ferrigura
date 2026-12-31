//! The `mermaid <id>["Title"] { … }` block of a flowchart and a state diagram: what counts as one,
//! what the host keeps of it, and the errors that name it. The rules are Mermaid 13's (ADR-15),
//! with the narrower opener that `docs/diagrams/flowchart.md` describes.

use ferrigura_model::embed::EmbeddedDiagram;
use ferrigura_model::flowchart::{FlowchartDiagram, LabelType};
use ferrigura_model::state::StateDiagram;
use ferrigura_syntax::preprocess::prepare;
use ferrigura_syntax::{
    Diagram, ParseError, config, detect_prepared, header_word, parse, prepare_and_detect,
};

fn flowchart(text: &str) -> FlowchartDiagram {
    match parse(text) {
        Ok(Diagram::Flowchart(diagram)) => diagram,
        other => panic!("{text}\n{other:?}"),
    }
}

fn state(text: &str) -> StateDiagram {
    match parse(text) {
        Ok(Diagram::State(diagram)) => diagram,
        other => panic!("{text}\n{other:?}"),
    }
}

fn error(text: &str) -> ParseError {
    match parse(text) {
        Err(error) => error,
        Ok(diagram) => panic!("{text}\nparses as {diagram:?}"),
    }
}

fn ids(diagram: &FlowchartDiagram) -> Vec<&str> {
    diagram.vertices.iter().map(|v| v.id.as_str()).collect()
}

fn only(blocks: &[EmbeddedDiagram]) -> &EmbeddedDiagram {
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    &blocks[0]
}

#[test]
fn a_block_makes_a_node_and_keeps_its_text() {
    let diagram = flowchart(
        "flowchart LR\n  A --> auth\n  mermaid auth[\"Log in\"] {\n    sequenceDiagram\n      C->>S: hi\n\n    %% a comment\n  }\n  auth --> B\n",
    );
    assert_eq!(ids(&diagram), ["A", "auth", "B"]);
    assert_eq!(diagram.edges.len(), 2);
    let block = only(&diagram.blocks);
    assert_eq!(block.id, "auth");
    assert_eq!(block.title, "Log in");
    assert_eq!(block.label_type, LabelType::String);
    assert_eq!(block.text, "sequenceDiagram\n  C->>S: hi\n\n%% a comment");
    assert!(!block.folded);
    assert_eq!((block.line, block.indent), (3, 4));
}

#[test]
fn a_state_diagram_takes_blocks_at_the_top_and_in_a_composite() {
    let diagram = state(
        "stateDiagram-v2\n  [*] --> pay\n  mermaid pay[\"Payment\"] {\n    pie\n      \"a\" : 1\n  }\n  state Shop {\n    mermaid cart {\n      flowchart LR\n        A{x} --> B\n    }\n    cart --> done\n  }\n",
    );
    let texts: Vec<_> = diagram
        .blocks
        .iter()
        .map(|block| (block.id.as_str(), block.title.as_str(), block.text.as_str()))
        .collect();
    assert_eq!(
        texts,
        [
            ("pay", "Payment", "pie\n  \"a\" : 1"),
            ("cart", "", "flowchart LR\n  A{x} --> B"),
        ]
    );
    let states: Vec<&str> = diagram.states.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(states, ["root_start", "pay", "Shop"]);
}

#[test]
fn a_title_is_quoted_plain_or_markdown() {
    for (title, text, label_type) in [
        ("[\"a ] {b\"]", "a ] {b", LabelType::String),
        ("[ plain text ]", "plain text", LabelType::Text),
        ("[\"`**bold**`\"]", "**bold**", LabelType::Markdown),
        ("", "", LabelType::Text),
        ("[\"\"]", "", LabelType::String),
        // Sanitized as every node label is.
        ("[\"a < b\"]", "a &lt; b", LabelType::String),
    ] {
        let diagram = flowchart(&format!("flowchart LR\nmermaid x{title} {{\npie\n}}\n"));
        let block = only(&diagram.blocks);
        assert_eq!((block.title.as_str(), block.label_type), (text, label_type));
        assert_eq!(block.id, "x");
    }
}

#[test]
fn braces_in_the_body_open_and_close_levels() {
    let body =
        "classDiagram\n  class A {\n    +b()\n  }\n  namespace N {\n    class C {\n    }\n  }";
    let diagram = flowchart(&format!(
        "flowchart LR\n  mermaid x {{\n{body}\n  }}\n  x --> y"
    ));
    assert_eq!(only(&diagram.blocks).text, body);

    // A brace in a string opens nothing, and one in a comment neither.
    let body = "flowchart LR\n  A[\"{\"]\n  %% {\n  B[\"x {";
    let diagram = flowchart(&format!("flowchart LR\nmermaid x {{\n{body}\n}}\nx --> y"));
    assert_eq!(only(&diagram.blocks).text, body);
}

#[test]
fn a_block_can_follow_a_semicolon_in_a_flowchart_only() {
    let diagram = flowchart("flowchart LR\nA --> B; mermaid x {\npie\n}\nB --> x");
    assert_eq!(ids(&diagram), ["A", "B", "x"]);
    assert_eq!(only(&diagram.blocks).text, "pie");
    assert!(parse("stateDiagram-v2\nA --> B; mermaid x {\npie\n}").is_err());
    for end in ["}; ", "} ; ", "}  ;"] {
        let text = format!("flowchart LR\nmermaid x {{\npie\n{end}mermaid y {{\npie\n}} ;");
        assert_eq!(ids(&flowchart(&text)), ["x", "y"], "{text}");
    }
}

#[test]
fn a_block_can_be_a_member_of_a_subgraph() {
    let diagram = flowchart(
        "flowchart LR\nsubgraph S\n  mermaid x {\n    pie\n  }\n  A\nend\nsubgraph T\n  B\nend\nmermaid y {\npie\n}",
    );
    assert_eq!(diagram.subgraphs[0].nodes, ["x", "A"]);
    assert_eq!(diagram.blocks.len(), 2);
}

#[test]
fn a_blank_line_loses_no_more_than_it_has() {
    let diagram = flowchart("flowchart LR\nmermaid x {\n\t\tpie\n \n\t\t\"a\": 1\n}");
    assert_eq!(only(&diagram.blocks).text, "pie\n\n\"a\": 1");
}

#[test]
fn the_word_keeps_its_other_meanings() {
    for text in [
        "flowchart LR\n  mermaid --> B",
        "flowchart LR\n  mermaid[\"T\"] --> B{\"x\"}",
        "flowchart LR\n  mermaid{x}",
        "flowchart LR\n  mermaid & A --> B{\n  x }",
        "flowchart LR\n  A[\"text\n  mermaid x {\n  more\n  }\"]",
        "flowchart LR\n  accDescr {\n  mermaid x {\n  }\n  A",
        "flowchart LR\n  mermaidx --> B",
    ] {
        let diagram = flowchart(text);
        assert!(diagram.blocks.is_empty(), "{text}");
    }
    for text in [
        "stateDiagram-v2\n  mermaid --> B",
        "stateDiagram-v2\n  mermaid : text {",
        "stateDiagram-v2\n  state mermaid {\n    A --> B\n  }",
        "stateDiagram-v2\n  note left of A\n    mermaid x {\n    }\n  end note",
    ] {
        assert!(state(text).blocks.is_empty(), "{text}");
    }
    // No other diagram type takes blocks.
    assert!(parse("classDiagram\n  mermaid x {\n    pie\n  }").is_err());
}

#[test]
fn a_label_that_looks_like_a_block_does_not_hide_the_blocks_after_it() {
    let diagram = flowchart(
        "flowchart LR\n  A[\"text\n  mermaid no {\n  %% kept out\n  more\n  }\"]\n  mermaid yes {\n    pie\n  }",
    );
    assert_eq!(only(&diagram.blocks).id, "yes");
    assert_eq!(only(&diagram.blocks).line, 7);
    assert!(diagram.vertices[0].text.contains("more"), "{diagram:?}");
}

#[test]
fn an_opener_in_a_label_does_not_open_the_blocks_after_it_to_the_host() {
    let dark = "%%{init: {\"theme\": \"dark\"}}%%";
    for (text, ids) in [
        // No line closes the first opener.
        (
            format!("flowchart LR\nA[\"a\nmermaid z {{\nb\"]\nmermaid x {{\n{dark}\npie\n}}"),
            vec!["x"],
        ),
        // A line of a later label closes it, with blocks in between.
        (
            format!(
                "flowchart LR\nA[\"a\nmermaid z {{\nb\"]\nmermaid x {{\n{dark}\npie\n}}\nmermaid y {{\n{dark}\npie\n}}\nB[\"c\n}}\n\"]"
            ),
            vec!["x", "y"],
        ),
        (
            format!(
                "stateDiagram-v2\nnote right of A\nmermaid z {{\nend note\nstate S {{\nmermaid x {{\n{dark}\npie\n}}\n}}"
            ),
            vec!["x"],
        ),
        // The line that ends the note is in what the opener would take.
        (
            format!(
                "stateDiagram-v2\nstate S {{\nnote right of A\nmermaid z {{\nmermaid y {{\nend note\n}}\nmermaid x {{\n{dark}\npie\n}}"
            ),
            vec!["x"],
        ),
        // Any number of openers can be none.
        (
            format!(
                "flowchart LR\nA[\"\n{}\"]\nmermaid x {{\n{dark}\npie\n}}",
                "mermaid z {\n".repeat(50)
            ),
            vec!["x"],
        ),
        // The label ends between two looks of the scanner, before the openers of both blocks.
        (
            format!(
                "flowchart LR\nA[\"\n{}\"]\nmermaid x {{\n{dark}\npie\n}}\nmermaid y {{\n{dark}\npie\n}}",
                "mermaid z {\n".repeat(9)
            ),
            vec!["x", "y"],
        ),
        // The quote that a block leaves open does not reach the entities after it.
        (
            format!(
                "flowchart LR\nmermaid x {{\npie\n\"a : 1\n}}\nA[\"#quot;\"] --> B[\"b\nmermaid z {{\n}}\"]\nmermaid y {{\n{dark}\npie\n}}"
            ),
            vec!["x", "y"],
        ),
    ] {
        let read = config::read(&text).expect("the configuration is valid");
        assert!(!format!("{read:?}").contains("dark"), "{text}\n{read:?}");
        let blocks = match parse(&text) {
            Ok(Diagram::Flowchart(diagram)) => diagram.blocks,
            Ok(Diagram::State(diagram)) => diagram.blocks,
            other => panic!("{text}\n{other:?}"),
        };
        let found: Vec<&str> = blocks.iter().map(|block| block.id.as_str()).collect();
        assert_eq!(found, ids, "{text}");
    }
}

#[test]
fn an_opener_in_a_tooltip_of_more_than_one_line_is_none() {
    for id in ["x", "y"] {
        let text = format!(
            "stateDiagram-v2\nclick A \"url\" \"hello\nmermaid x {{\nwrong\n}}\nworld\"\nmermaid {id} {{\n%%{{init: {{\"theme\": \"dark\"}}}}%%\npie\n}}"
        );
        let diagram = state(&text);
        let block = only(&diagram.blocks);
        assert_eq!((block.id.as_str(), block.line), (id, 7));
        assert!(block.text.ends_with("pie"), "{block:?}");
        assert!(
            format!("{:?}", diagram.links).contains("wrong"),
            "{diagram:?}"
        );
        let read = config::read(&text).expect("the configuration is valid");
        assert!(!format!("{read:?}").contains("dark"), "{read:?}");
    }
}

#[test]
fn an_opener_in_any_text_of_more_than_one_line_is_none() {
    for before in [
        "flowchart LR\naccDescr {\nmermaid z {\n}\n",
        "flowchart LR\nA@{ label: \"a\nmermaid z {\nb\" }\n",
        "flowchart LR\nA@{\n  label: |\n    mermaid z {\n}\n",
        "flowchart LR\nA[\"`a\nmermaid z {\nb`\"]\n",
        "flowchart LR\nclick A call f(\nmermaid z {\n)\n",
        "flowchart LR\nclick A call f\nmermaid z {\n()\n",
        "stateDiagram-v2\naccDescr {\nmermaid z {\n}\n",
        "stateDiagram-v2\nstate \"a\nmermaid z {\nb\" as S\n",
        "stateDiagram-v2\nnote \"a\nmermaid z {\nb\" as N\n",
        // The rest of the line is read as something else.
        "flowchart LR\nA -- a\nmermaid z {\n--> B\n",
        "stateDiagram-v2\nstate \"a\" as\nmermaid z {\nA --> B\n}\n",
    ] {
        let text = format!("{before}mermaid x {{\npie\n}}");
        let blocks = match parse(&text) {
            Ok(Diagram::Flowchart(diagram)) => diagram.blocks,
            Ok(Diagram::State(diagram)) => diagram.blocks,
            other => panic!("{text}\n{other:?}"),
        };
        assert_eq!(only(&blocks).id, "x", "{text}");
    }
}

#[test]
fn no_block_comes_after_a_text_that_the_host_cannot_read() {
    for before in ["flowchart LR\nA[\"`a`b\"]", "stateDiagram-v2\nscale x"] {
        let text = format!("{before}\n{}", "mermaid x {\npie\n}\n".repeat(2));
        let (prepared, _) = prepare_and_detect(&text).expect("detects");
        assert!(!prepared.has_blocks(), "{text}");
        assert_eq!(error(&text).line, 2, "{text}");
    }
}

#[test]
fn a_quote_without_an_end_is_an_error_at_the_block_after_it() {
    let quote = "stateDiagram-v2\nA --> \"B\n";
    assert!(parse(quote).is_ok());
    let found = error(&format!("{quote}mermaid x {{\npie\n}}"));
    assert_eq!((found.line, found.column), (3, 1), "{found}");
    assert!(found.message.starts_with("Unclosed string"), "{found}");
}

#[test]
fn a_label_keeps_every_line_that_looks_like_an_opener() {
    let label = "A[\"\nmermaid z {\ntext\n}\"]\n";
    let text = format!("flowchart LR\n{}mermaid x {{\npie\n}}", label.repeat(100));
    let diagram = flowchart(&text);
    assert_eq!(only(&diagram.blocks).text, "pie");
    assert_eq!(only(&diagram.blocks).line, 402);
    assert!(diagram.vertices[0].text.contains("text"), "{diagram:?}");
}

#[test]
fn the_configuration_of_a_text_is_read_without_its_blocks() {
    let block = "mermaid x {\n%%{init: {\"theme\": \"dark\"}}%%\npie\n}";
    for host in ["flowchart LR", "stateDiagram-v2"] {
        let read = config::read(&format!("{host}\n{block}")).expect("the configuration is valid");
        assert_eq!(
            read,
            config::read(host).expect("the configuration is valid"),
            "{host}"
        );
        // Also from a source that was prepared alone, so that nothing has looked for its blocks.
        let prepared = prepare(&format!("{host}\n{block}")).expect("the text is valid");
        assert_eq!(
            config::read_prepared(&prepared, detect_prepared(&prepared)),
            Ok(read),
            "{host}"
        );
    }
}

#[test]
fn a_directive_does_not_reach_out_of_its_block() {
    // The first block's directive has no end. The one after it is the next block's.
    for unfinished in ["%%{init: {\"a\":1}", "%%{init: {", "pie %%{init: {\"a\": {"] {
        for host in ["flowchart LR", "stateDiagram-v2"] {
            let text = format!(
                "{host}\nmermaid x {{\n{unfinished}\n}}\nmermaid y {{\n%%{{init: {{}}}}%%\npie\n}}\nx@{{ view: collapsed }}"
            );
            let blocks = match parse(&text) {
                Ok(Diagram::Flowchart(diagram)) => diagram.blocks,
                Ok(Diagram::State(diagram)) => diagram.blocks,
                other => panic!("{text}\n{other:?}"),
            };
            let texts: Vec<(&str, &str)> = blocks
                .iter()
                .map(|block| (block.id.as_str(), block.text.as_str()))
                .collect();
            assert_eq!(texts, [("x", unfinished), ("y", "%%{init: {}}%%\npie")]);
        }
    }
    // Its own lines are no levels of the block, however it breaks them.
    for directive in [
        "%%{init: { \"theme\": \"dark\",\n  \"pie\": {}\n}}%%",
        "%%{wrap}%%%%{init: {\n}\n}%%",
        "%% {",
    ] {
        let diagram = flowchart(&format!(
            "flowchart LR\nmermaid x {{\n{directive}\npie\n}}\nx --> y"
        ));
        assert_eq!(only(&diagram.blocks).text, format!("{directive}\npie"));
        assert_eq!(ids(&diagram), ["x", "y"]);
    }
}

#[test]
fn a_directive_on_the_opening_line_is_the_hosts() {
    for host in ["flowchart LR", "stateDiagram-v2"] {
        for directive in [
            "%%{init: {\"theme\": \"forest\"}}%%",
            "%%{init: {\n\"theme\": \"forest\"\n}}%%",
        ] {
            let text = format!(
                "{host}\n  mermaid x {{ {directive}\n%%{{init: {{\"theme\": \"dark\"}}}}%%\npie\n}}"
            );
            let read = format!("{:?}", config::read(&text).expect("valid"));
            assert!(read.contains("forest") && !read.contains("dark"), "{read}");
            let (prepared, _) = prepare_and_detect(&text).expect("detects");
            assert!(prepared.has_blocks(), "{text}");
            let blocks = match parse(&text) {
                Ok(Diagram::Flowchart(diagram)) => diagram.blocks,
                Ok(Diagram::State(diagram)) => diagram.blocks,
                other => panic!("{text}\n{other:?}"),
            };
            let block = only(&blocks);
            assert_eq!(
                block.text, "%%{init: {\"theme\": \"dark\"}}%%\npie",
                "{text}"
            );
            assert_eq!((block.line, block.column), (2, 3));
            assert_eq!(block.text_line, 2 + directive.lines().count());
        }
    }
}

#[test]
fn an_id_is_one_that_the_other_statements_can_name() {
    // What the host reads as something else, or as more than one word, opens no block.
    for (host, ids) in [
        ("flowchart LR", vec!["a--", "end", "style", "a^b", "graph"]),
        (
            "stateDiagram-v2",
            vec!["foo-bar", "note", "state", "class", "style"],
        ),
    ] {
        for id in ids {
            let text = format!("{host}\nmermaid {id} {{\npie\n}}");
            let (prepared, _) = prepare_and_detect(&text).expect("detects");
            assert!(!prepared.has_blocks(), "{text}");
        }
    }
    for id in ["a-b", "a.b", "a/b", "_a", "1", "größe", "default", "x_y"] {
        let diagram = flowchart(&format!(
            "flowchart LR\nmermaid {id} {{\npie\n}}\n{id} --> B\n{id}@{{ view: collapsed }}"
        ));
        assert_eq!(ids(&diagram), [id, "B"]);
        assert!(only(&diagram.blocks).folded, "{id}");
    }
    for id in ["a.b", "a/b", "_a", "1", "größe", "x_y"] {
        let diagram = state(&format!(
            "stateDiagram-v2\nmermaid {id} {{\npie\n}}\n{id} --> B\n{id}@{{ view: collapsed }}"
        ));
        assert!(only(&diagram.blocks).folded, "{id}");
    }
}

#[test]
fn the_host_does_not_read_the_block() {
    // A quote that is not closed, an entity, and a line that ends in a brace.
    let diagram = flowchart(
        "flowchart LR\n  mermaid x {\n    pie\n      \"a#quot; : 1\n  }\n  x --> B[\"#quot;b#quot;\"]",
    );
    assert_eq!(only(&diagram.blocks).text, "pie\n  \"a#quot; : 1");
    assert_eq!(ids(&diagram), ["x", "B"]);
}

#[test]
fn the_directives_of_a_block_are_its_own() {
    let text = "%%{init: {\"theme\": \"forest\"}}%%\nflowchart LR\n  mermaid x {\n    %%{init: {\n      \"theme\": \"dark\"\n    }}%%\n    pie\n  }\n  x --> y";
    let (prepared, kind) = prepare_and_detect(text).expect("the text is a flowchart");
    let read = config::read_prepared(&prepared, Some(kind)).expect("the configuration is valid");
    let read = format!("{read:?}");
    assert!(read.contains("forest") && !read.contains("dark"), "{read}");
    let diagram = flowchart(text);
    assert_eq!(
        only(&diagram.blocks).text,
        "%%{init: {\n  \"theme\": \"dark\"\n}}%%\npie"
    );
}

#[test]
fn lines_count_from_the_start_of_the_whole_text() {
    let diagram = flowchart(
        "---\ntitle: T\n---\n%% a comment\n%%{init: {\n}}%%\nflowchart LR\n  A\n  mermaid x {\n    pie\n  }",
    );
    let block = only(&diagram.blocks);
    assert_eq!((block.line, block.column), (9, 3));
    let diagram = flowchart("flowchart LR\n%%{wrap}%% ä --> B; mermaid x {\npie\n}");
    let block = only(&diagram.blocks);
    assert_eq!((block.line, block.column), (2, 21));
    // Text for the grammar alone still has its bodies in it.
    let diagram = ferrigura_syntax::flowchart::parse_grammar(
        "flowchart LR\nA\nmermaid x {\n  pie\n  \"a\": 1\n}",
    )
    .expect("the grammar takes a block");
    let block = only(&diagram.blocks);
    assert_eq!((block.text.as_str(), block.line), ("pie\n\"a\": 1", 3));
    assert_eq!(block.column, 1);
    let diagram = ferrigura_syntax::state::parse_grammar("stateDiagram-v2\nmermaid x {\n}\n")
        .expect("the grammar takes an empty block");
    assert_eq!(only(&diagram.blocks).text, "");
}

#[test]
fn the_column_of_an_opener_is_the_one_in_the_text_as_written() {
    for (before, title) in [
        ("A[\"#quot;\"]; %%{wrap}%% ", ""),
        ("%%{init: {\n}}%% style A fill:#fff; ", "[\"#quot;\"]"),
        ("A[mermaid]; ", "[\"mermaid\"]"),
        ("é; ", ""),
    ] {
        let text = format!("flowchart LR\nA\n{before}mermaid x{title} {{\npie\n}}");
        let block = only(&flowchart(&text).blocks).clone();
        let lines: Vec<&str> = before.split('\n').collect();
        let last = lines[lines.len() - 1];
        assert_eq!(block.line, 2 + lines.len(), "{text}");
        assert_eq!(block.column, last.chars().count() + 1, "{text}");
        assert_eq!(block.text_line, block.line + 1, "{text}");
    }
    // The rest of the opening line is a directive and a comment.
    let text = "flowchart LR\n  mermaid x {%%{init: {\n}}%%\u{2028}%% mermaid\npie\n}";
    let diagram = flowchart(text);
    let block = only(&diagram.blocks);
    assert_eq!((block.line, block.column, block.text_line), (2, 3, 4));
}

#[test]
fn a_comment_after_a_line_separator_leaves_the_next_line_alone() {
    let block = "mermaid x {\npie\n}";
    for host in ["flowchart LR\nA", "stateDiagram-v2\nclassDef a fill:red"] {
        let text = format!("{host}\u{2028}%% a comment\n{block}");
        let blocks = match parse(&text) {
            Ok(Diagram::Flowchart(diagram)) => diagram.blocks,
            Ok(Diagram::State(diagram)) => diagram.blocks,
            other => panic!("{text}\n{other:?}"),
        };
        assert_eq!(only(&blocks).text, "pie", "{text}");
    }
}

#[test]
fn a_block_folds_before_or_after_it_is_written() {
    for text in [
        "flowchart LR\nmermaid x {\npie\n}\nx@{ view: collapsed }",
        "flowchart LR\nx@{ view: collapsed }\nmermaid x {\npie\n}",
        "flowchart LR\nmermaid x {\npie\n}\nA --> x@{ view: expanded }\nx@{ view: \"collapsed\" }",
    ] {
        assert!(only(&flowchart(text).blocks).folded, "{text}");
    }
    let text = "flowchart LR\nx@{ view: collapsed }\nmermaid x {\npie\n}\nx@{ view: open }";
    assert!(!only(&flowchart(text).blocks).folded);
    for text in [
        "stateDiagram-v2\nmermaid x {\npie\n}\nx@{ view: collapsed }",
        "stateDiagram-v2\nx@{view: 'collapsed'}\nstate S {\nmermaid x {\npie\n}\n}",
        "stateDiagram-v2\nstate S {\nx@{ view: collapsed }\n}\nmermaid x {\npie\n}",
    ] {
        assert!(only(&state(text).blocks).folded, "{text}");
    }
}

#[test]
fn a_state_diagram_takes_shape_data_for_a_fold_only() {
    let takes =
        "`@{ … }` in a state diagram takes only `view: collapsed`, which folds a `mermaid` block.";
    for (data, message) in [
        ("@{ shape: rect }", takes),
        ("@{ view: collapsed, x: 1 }", takes),
        ("@{ view: open }", takes),
        ("@{ }", takes),
        (
            "@{ view: collapsed",
            "Unclosed `@{`: add `}` at the end of the line to close it.",
        ),
    ] {
        let error = error(&format!(
            "stateDiagram-v2\nmermaid x {{\npie\n}}\n  x{data}\n"
        ));
        assert_eq!(error.message, message, "{data}");
        assert_eq!((error.line, error.column), (5, 3));
    }
    let error = error("stateDiagram-v2\nA --> B\nB@{ view: collapsed }");
    assert_eq!(
        error.message,
        "`@{ view: collapsed }` folds a `mermaid` block, and `B` is not one. Folding other states is not supported."
    );
    assert_eq!(error.line, 3);
}

#[test]
fn an_unclosed_block_is_an_error_at_its_opener() {
    for host in ["flowchart LR", "stateDiagram-v2"] {
        let error = error(&format!(
            "{host}\n%% a comment\nA --> x\n  mermaid x[\"T\"] {{\n    classDiagram\n    class A {{\n    }}\n"
        ));
        assert_eq!(
            error.message,
            "Unclosed block: the `mermaid x` block has no closing `}`. Add `}` on its own line to close it."
        );
        assert_eq!((error.line, error.column), (4, 3));
        // The host has a directive that takes the opener of a level along.
        let hidden = "mermaid x {\n%%{init: {\nclass A {%%{init: {\n}}%%\n}\n";
        let error = crate::error(&format!("{host}\n{hidden}"));
        assert!(error.message.starts_with("Unclosed block"), "{error}");
        assert_eq!(error.line, 2, "{error}");
    }
}

#[test]
fn an_id_names_one_thing() {
    let block = "mermaid x {\npie\n}\n";
    let shaped = "Duplicate id `x`: it names the `mermaid x` block, so it cannot also be a node with its own shape or label. Rename the node, or drop its shape and label to connect to the block.";
    let subgraph = "Duplicate id `x`: a subgraph has the id of the `mermaid x` block. Give the block its own id.";
    let edge =
        "Duplicate id `x`: an edge has the id of the `mermaid x` block. Give the block its own id.";
    let twice =
        "Duplicate block id `x`: another `mermaid x` block has it. Give each block its own id.";
    for (text, line, message) in [
        (format!("{block}{block}"), 5, twice),
        (format!("{block}A --> x[Label]"), 5, shaped),
        (format!("{block}x@{{ shape: circle }}"), 5, shaped),
        (format!("x@{{ label: \"Other\" }}\n{block}"), 3, shaped),
        (format!("x(round)\n{block}"), 3, shaped),
        (format!("{block}subgraph x\nA\nend"), 5, subgraph),
        (format!("subgraph x\nA\nend\n{block}"), 5, subgraph),
        (format!("A x@--> B\n{block}"), 3, edge),
        (format!("{block}A x@--> B"), 5, edge),
        (
            format!("A --> B\n{}", block.replace('x', "L_A_B_0")),
            3,
            "Duplicate id `L_A_B_0`: an edge has the id of the `mermaid L_A_B_0` block. Give the block its own id.",
        ),
        (
            format!("{}A --> B", block.replace('x', "L_A_B_0")),
            5,
            "Duplicate id `L_A_B_0`: an edge has the id of the `mermaid L_A_B_0` block. Give the block its own id.",
        ),
    ] {
        let error = error(&format!("flowchart LR\n{text}"));
        assert_eq!(
            (error.line, error.message.as_str()),
            (line, message),
            "{text}"
        );
    }
    let described = "Duplicate id `x`: it names the `mermaid x` block, so it cannot also be a composite state or a state with a description. Rename the state, or drop its description and body to refer to the block.";
    for (text, line, message) in [
        (format!("{block}{block}"), 5, twice),
        (format!("{block}A --> B\nx : text"), 6, described),
        (format!("state x {{\nA\n}}\n{block}"), 2, described),
        (format!("state \"D\" as x\n{block}"), 2, described),
        (format!("{block}state x <<choice>>"), 5, described),
        (
            "mermaid root {\npie\n}\n".to_owned(),
            2,
            "The id `root` belongs to the diagram itself. Give the `mermaid root` block another id.",
        ),
    ] {
        let error = error(&format!("stateDiagram-v2\n{text}"));
        assert_eq!(
            (error.line, error.message.as_str()),
            (line, message),
            "{text}"
        );
    }
    // The ids of the start and the end states come from their composite.
    for (text, id, line) in [
        ("[*] --> A\nmermaid root_start {\npie\n}", "root_start", 3),
        ("mermaid root_end {\npie\n}\nA --> [*]", "root_end", 2),
        (
            "state S {\n[*] --> A\nmermaid S_start {\npie\n}\n}",
            "S_start",
            4,
        ),
        (
            "mermaid S_end {\npie\n}\nstate S {\nA --> [*]\n}",
            "S_end",
            2,
        ),
    ] {
        let error = error(&format!("stateDiagram-v2\n{text}"));
        assert_eq!(
            (error.line, error.message),
            (
                line,
                format!(
                    "Duplicate id `{id}`: a `[*]` state has the id of the `mermaid {id}` block. Give the block its own id."
                )
            ),
            "{text}"
        );
    }
    state(
        "stateDiagram-v2\nA --> [*]\nmermaid root_start {\npie\n}\nmermaid S_start {\npie\n}\nstate S {\nB\n}",
    );
    // Statements that only refer to the block are fine.
    flowchart(&format!(
        "flowchart LR\nA --> x\n{block}x:::big\nstyle x fill:#eee\nclass x small\nclick x \"https://example.com\""
    ));
    state(&format!(
        "stateDiagram-v2\nA --> x\n{block}x --> B\nnote right of x : text\nclass x big\nstyle x fill:#eee"
    ));
}

#[test]
fn a_model_without_blocks_has_no_key_for_them() {
    let json = serde_json::to_value(flowchart("flowchart LR\nA --> B")).expect("a model is JSON");
    assert!(json.get("blocks").is_none());
    let json = serde_json::to_value(flowchart("flowchart LR\nmermaid x[T] {\n  pie\n}"))
        .expect("a model is JSON");
    assert_eq!(
        json["blocks"],
        serde_json::json!([{
            "id": "x", "title": "T", "labelType": "text", "text": "pie", "folded": false,
        }])
    );
}

#[test]
fn many_blocks_and_openers_stay_linear() {
    let blocks = "mermaid x {\npie\n}\n".repeat(5_000);
    assert!(
        error(&format!("flowchart LR\n{blocks}"))
            .message
            .starts_with("Duplicate")
    );
    let blocks: String = (0..10_000)
        .map(|index| format!("mermaid x{index} {{\npie\n}}\n"))
        .collect();
    for host in ["flowchart LR", "stateDiagram-v2"] {
        let found = match parse(&format!("{host}\n{blocks}")) {
            Ok(Diagram::Flowchart(diagram)) => diagram.blocks,
            Ok(Diagram::State(diagram)) => diagram.blocks,
            other => panic!("{other:?}"),
        };
        assert_eq!(found.len(), 10_000);
        assert_eq!(found[9_999].line, 2 + 9_999 * 3);
    }
    let openers = "mermaid x {\n".repeat(10_000);
    assert!(
        error(&format!("flowchart LR\n{openers}"))
            .message
            .starts_with("Unclosed")
    );
    // Openers in labels, blocks that no line closes, and long bodies next to a comment.
    let labels = "A[\"\nmermaid x {\n}\"]\n".repeat(5_000);
    assert!(parse(&format!("flowchart LR\n{labels}")).is_ok());
    let unfinished = "mermaid x {\n%%{init: {\n".repeat(5_000);
    assert!(parse(&format!("flowchart LR\n{unfinished}")).is_err());
    let comments = "%% ok\n".repeat(20_000);
    let text = format!("flowchart LR\n%% comment\nmermaid x {{\n{comments}pie\n}}");
    assert_eq!(only(&flowchart(&text).blocks).line, 3);
    // Long lines, and a note that ends after many openers or never does.
    for statement in [";mermaid x[a]", ";mermaid"] {
        let line = statement.repeat(40_000);
        assert!(parse(&format!("flowchart LR\nA{line}{{")).is_err());
    }
    let directives = "%%{wrap}%%".repeat(40_000);
    let text = format!("flowchart LR\nmermaid x {{\n{directives}\npie\n}}");
    assert_eq!(only(&flowchart(&text).blocks).text.lines().count(), 2);
    let blank = "\n".repeat(40_000);
    let text = format!(
        "stateDiagram-v2\nnote right of A\n{blank}abc\nend note\n{}",
        "mermaid x {\n}"
    );
    assert!(parse(&text).is_ok());
    // Notes that end after an opener, and blocks with a directive that does not end.
    let notes: String = (0..5_000)
        .map(|index| {
            format!("note right of A\nlong text\nmermaid z {{\nend note\nmermaid x{index} {{\n%%{{init: {{\n}}\n")
        })
        .collect();
    assert!(parse(&format!("stateDiagram-v2\n{notes}")).is_ok());
    let note = format!("stateDiagram-v2\nnote right of A\n{openers}");
    assert!(parse(&note).is_err());
    let Ok(Diagram::State(diagram)) = parse(&format!("{note}end note\nmermaid y {{\npie\n}}"))
    else {
        panic!("the note ends");
    };
    assert_eq!(only(&diagram.blocks).id, "y");
}

#[test]
fn a_broken_front_matter_is_an_error_before_the_blocks_are_read() {
    let front = "---\na: [\n---\n";
    let block = "  mermaid x {\n    pie\n  }\n";
    assert!(ferrigura_syntax::flowchart::parse(&format!("{front}flowchart LR\n{block}")).is_err());
    assert!(ferrigura_syntax::state::parse(&format!("{front}stateDiagram-v2\n{block}")).is_err());
}

#[test]
fn a_prepared_text_says_whether_it_has_blocks_and_what_it_starts_with() {
    let has_blocks = |text: &str| {
        let (prepared, _) = prepare_and_detect(text).expect("detects");
        prepared.has_blocks()
    };
    assert!(has_blocks("flowchart LR\n  mermaid x {\n    pie\n  }\n"));
    assert!(!has_blocks("flowchart LR\n  mermaid --> x"));
    // Only a flowchart and a state diagram take blocks.
    assert!(!has_blocks("mindmap\n  mermaid x {\n  }\n"));

    for (text, word) in [
        ("hello world", "hello"),
        ("hello(world)", "hello"),
        ("%%{init: {}}%%\n%% a comment\n\n  hello: x", "hello"),
        ("---\ntitle: x\n---\nhello;", "hello"),
        ("%% only a comment", ""),
        ("", ""),
    ] {
        let prepared = prepare(text).expect("prepares");
        assert_eq!(header_word(&prepared), word, "{text}");
        assert!(!prepared.has_blocks(), "{text}");
    }
}

#[test]
fn a_half_written_opener_is_no_block() {
    for opener in [
        "mermaid abc",
        "mermaid x[abc",
        "mermaid x[\"abc",
        "mermaid x[\"abc\n",
        "mermaid x[\"a\"b] {",
        "mermaid x[a\"b] {\n  }",
        "mermaid #quot;x {\n  }",
        "mermaid x#quot; {\n  }",
    ] {
        for host in ["flowchart LR", "stateDiagram-v2"] {
            let text = format!("{host}\n  {opener}");
            let (prepared, _) = prepare_and_detect(&text).expect("detects");
            assert!(!prepared.has_blocks(), "{text}");
        }
    }
}

#[test]
fn nothing_follows_the_closing_brace_in_a_flowchart() {
    let found = error("flowchart LR\n  mermaid x {\n    pie\n  } A --> B\n");
    assert_eq!(found.line, 4, "{found}");
}
