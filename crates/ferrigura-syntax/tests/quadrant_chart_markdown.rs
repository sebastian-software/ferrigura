//! The quadrant texts read from Markdown strings, which Mermaid 13 draws as Markdown (D225).

use ferrigura_syntax::quadrant_chart::parse;

#[test]
fn a_text_that_starts_with_a_markdown_string_is_marked_as_markdown() {
    // The grammar gives a text the type `markdown` when it starts with a markdown string;
    // Mermaid 13 reads such a label as Markdown (D225).
    let model = parse(concat!(
        "quadrantChart\n",
        "  x-axis \"`**Low**`\" --> \"High\"\n",
        "  y-axis Bottom --> \"`*Top*`\"\n",
        "  quadrant-1 \"`We **expand**`\"\n",
        "  quadrant-2 \"Plain\"\n",
        "  quadrant-3 \"`*Top*`\"\n",
        "  \"`**A**`\": [0.3, 0.6]\n",
        "  B: [0.4, 0.2]\n",
    ))
    .expect("parses");
    assert_eq!(
        model.markdown_texts,
        ["**Low**", "*Top*", "We **expand**", "**A**"]
    );
    assert_eq!(model.quadrant1_text, "We **expand**");
    // A text written twice as Markdown is recorded once.
    assert_eq!(model.quadrant3_text, "*Top*");
}

#[test]
fn a_chart_without_markdown_strings_marks_nothing() {
    let model = parse("quadrantChart\n  quadrant-1 \"Plain\"\n  A: [0.3, 0.6]\n").expect("parses");
    assert!(model.markdown_texts.is_empty());
}
