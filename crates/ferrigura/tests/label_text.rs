//! Label text read as Mermaid 13 reads it (`packages/core/src/text`): character references,
//! the drawn tags, written line breaks, the Markdown default of each type, and the comma pieces of
//! a style value. The inputs are Mermaid 13's own fixtures (`e2e/diagrams/*/…/*.mmd`) where it has
//! one. These are not ports of 12.4.1 specs and do not count toward the spec coverage.

use ferrigura::render;
use ferrigura_model::value::Value;

fn svg(source: &str) -> String {
    render(source, &Value::empty_object()).expect("renders")
}

/// The text of every `<text>` element, its rows joined with a line feed and its references read.
fn texts(svg: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = svg;
    while let Some(start) = rest.find("<text") {
        let body_start = start + rest[start..].find('>').expect("a closed tag") + 1;
        let end = body_start + rest[body_start..].find("</text>").expect("a closed text");
        let body = &rest[body_start..end];
        let mut text = String::new();
        let mut rows = 0;
        let mut in_tag = false;
        let mut tag = String::new();
        for c in body.chars() {
            match (in_tag, c) {
                (false, '<') => {
                    in_tag = true;
                    tag.clear();
                }
                (true, '>') => {
                    in_tag = false;
                    if tag.contains("text-outer-tspan") {
                        if rows > 0 {
                            text.push('\n');
                        }
                        rows += 1;
                    }
                }
                (true, c) => tag.push(c),
                (false, c) => text.push(c),
            }
        }
        out.push(
            text.replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace("&amp;", "&")
                .trim()
                .to_owned(),
        );
        rest = &rest[end..];
    }
    out
}

/// The words drawn bold.
fn bold_words(svg: &str) -> Vec<String> {
    svg.split(r#"font-weight="bold""#)
        .skip(1)
        .filter_map(|after| {
            let start = after.find('>')? + 1;
            let end = start + after[start..].find('<')?;
            Some(after[start..end].trim().to_owned())
        })
        .collect()
}

fn has_text(svg: &str, expected: &str) -> bool {
    texts(svg).iter().any(|text| text == expected)
}

#[test]
fn entity_names_draw_as_their_characters_and_unknown_names_as_written() {
    // `flowchart/baseline/text/entity-names.mmd` (#396, D561).
    let flowchart = svg(r##"flowchart LR
  A["x #colon; y #semi; #dollar;5 #vert; ok"] --> B["#lpar;a#rpar; #lsqb;b#rsqb; #lcub;c#rcub;"]
  B -->|"50#percnt; #plus; tax"| C["unknown #bogus; stays"]
  C --> D["typed &bogus; stays"]
"##);
    for expected in [
        "x : y ; $5 | ok",
        "(a) [b] {c}",
        "50% + tax",
        "unknown #bogus; stays",
        "typed &bogus; stays",
    ] {
        assert!(
            has_text(&flowchart, expected),
            "{expected}: {:?}",
            texts(&flowchart)
        );
    }

    // `state-diagram-v2/baseline/text/entity-names.mmd`.
    let state = svg("stateDiagram-v2
  A --> B: foo#colon; bar
  B --> C: unknown #bogus; stays
  C: a #semi; b #num;1
");
    for expected in ["foo: bar", "unknown #bogus; stays", "a ; b #1"] {
        assert!(
            has_text(&state, expected),
            "{expected}: {:?}",
            texts(&state)
        );
    }

    // `er-diagram/baseline/text/entity-names.mmd`.
    let er = svg(r##"erDiagram
  A["x #colon; y #semi; #num;1"] {
    string name "unknown #bogus; stays"
  }
  A ||--o{ B : "50#percnt; #plus; tax"
"##);
    for expected in ["x : y ; #1", "unknown #bogus; stays", "50% + tax"] {
        assert!(has_text(&er, expected), "{expected}: {:?}", texts(&er));
    }
}

#[test]
fn only_the_names_mermaid_13_knows_are_decoded() {
    // `&hearts;` is in Mermaid 13's table, `&alpha;` is not; a legacy name needs no `;`.
    let svg = svg("flowchart LR\n  A[\"&hearts; &alpha; #35; &ampx\"]\n");
    assert!(has_text(&svg, "♥ &alpha; # &x"), "{:?}", texts(&svg));
}

#[test]
fn a_reference_after_a_mid_line_directive_stays_as_written() {
    // #1655: the directive is removed, and `#y;` is not a name Mermaid 13 knows.
    let svg = svg("flowchart LR\n  A[\"x %%{init: {}}%% #y;\"]\n");
    assert!(has_text(&svg, "x #y;"), "{:?}", texts(&svg));
}

#[test]
fn gantt_and_pie_decode_typed_references() {
    // D563: gantt decodes a typed `&amp;`; pie reads the same references.
    let gantt =
        svg("gantt\n  title A &amp; B #colon;\n  section S\n  T &amp; #35; : a, 2024-01-01, 1d\n");
    assert!(has_text(&gantt, "A & B :"), "{:?}", texts(&gantt));
    assert!(has_text(&gantt, "T & #"), "{:?}", texts(&gantt));

    let pie = svg("pie title P #colon; &amp;\n  \"a #percnt;\" : 1\n");
    assert!(has_text(&pie, "P : &"), "{:?}", texts(&pie));
    assert!(has_text(&pie, "a %"), "{:?}", texts(&pie));
}

#[test]
fn bold_and_italic_tags_are_formatting_and_other_tags_are_text() {
    // D566, D710, D801: `<b>` draws bold; a tag Mermaid 13 does not draw stays as written.
    let svg = svg("flowchart LR\n  A[\"<b>b</b> <q>q</q>\"]\n");
    assert_eq!(bold_words(&svg), ["b"], "{svg}");
    assert!(has_text(&svg, "b <q>q</q>"), "{:?}", texts(&svg));
}

#[test]
fn a_written_line_break_breaks_the_line_in_every_type() {
    // D564, #763, #1368.
    let state = svg("stateDiagram-v2\n  A: one\\ntwo\n");
    assert!(has_text(&state, "one\ntwo"), "{:?}", texts(&state));

    let mindmap = svg("mindmap\n  root\n    one\\ntwo\n");
    assert!(has_text(&mindmap, "one\ntwo"), "{:?}", texts(&mindmap));

    // `sequence/baseline/text/written-backslash-n.mmd` draws a message on two lines.
    let sequence = svg("sequenceDiagram\n  A->>B: one\\ntwo\n");
    let texts = texts(&sequence);
    assert!(texts.iter().any(|text| text == "one"), "{texts:?}");
    assert!(texts.iter().any(|text| text == "two"), "{texts:?}");
}

#[test]
fn state_er_and_mindmap_read_every_label_as_markdown() {
    // D927, `state-diagram-v2/baseline/text/list-markers-and-backticks.mmd`.
    let state = svg("stateDiagram-v2
  A: - one
  C --> D : `code`
  D --> E : **bold** and *italic*
");
    assert!(has_text(&state, "• one"), "{:?}", texts(&state));
    assert!(has_text(&state, "code"), "{:?}", texts(&state));
    assert_eq!(bold_words(&state), ["bold"], "{state}");

    // `er-diagram/baseline/text/markdown-emphasis.mmd`: every cell of an attribute.
    let er = svg(r##"erDiagram
  P["*Alias*"] {
    **bold** _it_ PK "a __comment__"
  }
"##);
    assert!(has_text(&er, "Alias"), "{:?}", texts(&er));
    assert!(has_text(&er, "bold"), "{:?}", texts(&er));
    assert!(bold_words(&er).contains(&"comment".to_owned()), "{er}");

    // `mindmap/baseline/text/markdown-in-plain-labels.mmd`.
    let mindmap = svg("mindmap\n  Notes\n    **bold** and _italic_ without quotes\n");
    assert!(
        bold_words(&mindmap).contains(&"bold".to_owned()),
        "{mindmap}"
    );
}

#[test]
fn a_style_change_inside_a_word_draws_no_space() {
    // `er-diagram/visual-check/an-er-diagram-with-relationships-with-unicode-text-default.mmd`.
    let svg = svg("erDiagram\n  A {\n    string ema*i*l\n  }\n");
    assert!(has_text(&svg, "email"), "{:?}", texts(&svg));
}

#[test]
fn markdown_always_on_is_read_at_the_top_level_and_per_type() {
    // D799: the per-type value wins over the top-level one.
    let off = svg("---\nconfig:\n  markdownAlwaysOn: false\n---\nstateDiagram-v2\n  A: **x**\n");
    assert!(has_text(&off, "**x**"), "{:?}", texts(&off));

    let on = svg(
        "---\nconfig:\n  markdownAlwaysOn: false\n  state:\n    markdownAlwaysOn: true\n---\nstateDiagram-v2\n  A: **x**\n",
    );
    assert_eq!(bold_words(&on), ["x"], "{on}");
}

#[test]
fn class_labels_and_notes_are_plain_unless_markdown_is_switched_on() {
    // D938 (ec841d9): class reverts the Markdown default.
    let plain = svg("classDiagram\n  class A\n  note for A \"**plain** note\"\n");
    assert!(has_text(&plain, "**plain** note"), "{:?}", texts(&plain));

    let on = svg(
        "---\nconfig:\n  class:\n    markdownAlwaysOn: true\n---\nclassDiagram\n  class A\n  note for A \"**md** note\"\n",
    );
    assert!(bold_words(&on).contains(&"md".to_owned()), "{on}");
}

#[test]
fn a_mindmap_line_that_is_a_markdown_string_is_markdown() {
    // D225, #1368: drawn without its quotes and backticks.
    let svg = svg("mindmap\n  root\n    \"`**md** str`\"\n");
    assert!(has_text(&svg, "md str"), "{:?}", texts(&svg));
    assert!(bold_words(&svg).contains(&"md".to_owned()), "{svg}");
}

#[test]
fn a_comma_inside_a_style_value_keeps_the_value_whole() {
    // `flowchart/nightly-check/style-comma-values.mmd` (#1312, D706).
    let flowchart = svg("flowchart LR
  A --> B --> C
  style A fill:#fcc,font-family:Georgia, Times New Roman, serif
  classDef serif font-family:Courier New, monospace
  class C serif
");
    assert!(
        flowchart.contains("font-family:Georgia, Times New Roman, serif"),
        "{flowchart}"
    );
    assert!(
        flowchart.contains("font-family:Courier New, monospace"),
        "{flowchart}"
    );

    // `class-diagram/nightly-check/style-comma-values.mmd`, with each classDef after the
    // statement that names it, as 12.4.1's class DB applies a classDef when it is defined.
    let class = svg("classDiagram
  class A
  class B
  class D
  A --> B
  style A fill:rgb(255, 200, 200)
  style B stroke:hsl(210, 60%, 40%),stroke-width:3px
  cssClass \"D\" red
  classDef red fill:rgb(255, 0, 0),stroke:rgb(0, 0, 0)
");
    for expected in [
        "fill:rgb(255, 200, 200)",
        "stroke:hsl(210, 60%, 40%);stroke-width:3px",
        "fill:rgb(255, 0, 0);stroke:rgb(0, 0, 0)",
    ] {
        assert!(class.contains(expected), "{expected}: {class}");
    }

    // ER takes no parentheses in a style, so only a font list has a comma.
    let er = svg("erDiagram
  A ||--o{ B : has
  classDef c font-family:Georgia,serif
  A:::c
  style B font-family:Courier,monospace
");
    assert!(er.contains("font-family:Georgia, serif"), "{er}");
    assert!(er.contains("font-family:Courier, monospace"), "{er}");
}

#[test]
fn styled_text_draws_a_character_its_design_lacks_from_another_design_of_the_family() {
    // `er-diagram/visual-check/an-er-diagram-with-unicode-text-default.mmd`: the bold italic
    // design lacks `ζ`, which the bold has. The bold designs lack the spacing tonos `΄`, which has
    // no canonical decomposition, and the italic and bold designs lack `Ά`; the regular has both.
    // Each styled path draws them as text, from the family's style fallback.
    let mut failures = Vec::new();
    for (kind, source) in [
        ("<b> and <i>", "flowchart LR\n  A[\"<b>΄</b> <i>Ά</i>\"]\n"),
        (
            "flowchart Markdown",
            "flowchart LR\n  A[\"`**΄** *Ά* ***ζ***`\"]\n",
        ),
        ("state Markdown", "stateDiagram-v2\n  A: **΄** *Ά*\n"),
        (
            "ER Markdown",
            "erDiagram\n  _**testζ**_ {\n    string **΄** \"*Ά*\"\n  }\n",
        ),
        ("mindmap Markdown", "mindmap\n  root\n    **΄** _Ά_\n"),
    ] {
        let svg = svg(source);
        if svg.contains("fg-notdef") {
            failures.push(format!("{kind} draws a missing glyph"));
        }
        if !svg.contains("-sans-styles\"") {
            failures.push(format!("{kind} has no style fallback"));
        }
    }
    assert_eq!(failures, Vec::<String>::new());
}
