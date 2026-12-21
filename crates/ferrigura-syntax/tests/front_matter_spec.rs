//! Front matter and directives as Mermaid 13 reads them. Cases from Mermaid 13's
//! `packages/core/src/preprocess/preprocess.spec.ts` and `directives.spec.ts`, and the inputs of
//! its MIGRATION guide ("Front matter and directives"). Test names follow the spec's titles in
//! snake_case; the spec's `it.each` rows are one test each.
//!
//! The reference returns the front matter and the offset where the body starts. Here the body is
//! checked by parsing it: the front matter `title` of a pie chart, the configuration that
//! `config::read` returns, and the detected type.

use ferrigura_model::value::Value;
use ferrigura_syntax::{DiagramType, config, detect, pie};

/// The title a pie chart takes from its front matter.
fn title(text: &str) -> String {
    pie::parse(text)
        .unwrap_or_else(|error| panic!("does not parse: {error}"))
        .title
}

/// The theme the text configures, if any.
fn theme(text: &str) -> Option<String> {
    match config::read(text).expect("reads").get("theme") {
        Some(Value::String(theme)) => Some(theme.clone()),
        _ => None,
    }
}

mod front_matter {
    use super::*;

    #[test]
    fn closes_at_the_first_fence_line_and_dashes_inside_a_value_do_not_close() {
        assert_eq!(
            title("---\ntitle: foo---bar\n---\npie\n\"a\": 1"),
            "foo---bar"
        );
        let text = "---\ntitle: |\n   multi-line string\n   ---\n---\npie\n\"a\": 1";
        assert_eq!(title(text), "multi-line string\n---\n");
    }

    #[test]
    fn allows_trailing_blanks_on_the_fences_and_keeps_blank_lines_after_the_closing_fence() {
        assert_eq!(title("---   \ntitle: t\n---  \t\n\n\npie\n\"a\": 1"), "t");
    }

    #[test]
    fn skips_a_byte_order_mark_before_the_opening_fence() {
        let text = "\u{FEFF}---\ntitle: Hello\nconfig:\n  theme: dark\n---\npie\n  \"a\" : 1\n";
        assert_eq!(title(text), "Hello");
        assert_eq!(theme(text).as_deref(), Some("dark"));
    }

    #[test]
    fn skips_a_byte_order_mark_before_a_blank_line() {
        assert_eq!(title("\u{FEFF}\n---\ntitle: a\n---\npie\n\"a\": 1"), "a");
    }

    #[test]
    fn does_not_take_four_dashes_or_text_after_the_dashes_as_a_fence() {
        assert_eq!(detect("----\nfour dashes\n----\npie\n"), None);
        assert_eq!(detect("--- x\ntitle: a\n---\npie\n"), None);
    }

    #[test]
    fn accepts_a_closing_fence_at_the_end_of_the_text() {
        assert_eq!(
            config::read("%%{wrap}%%\n---\ntitle: a\n---").ok(),
            Some(Value::Object(
                [("wrap".to_owned(), Value::Bool(true))]
                    .into_iter()
                    .collect()
            ))
        );
    }

    #[test]
    fn does_not_close_on_a_fence_with_a_different_indent() {
        assert_eq!(detect("---\ntitle: foo\n   ---\n   pie"), None);
    }
}

/// Leading blank lines, `%%` comment lines and whole directive lines before the opening fence
/// (D704, D705). Mermaid 12 rejected these forms for its Jison types.
mod front_matter_after_leading_lines {
    use super::*;

    #[test]
    fn reads_the_front_matter_after_leading_blank_lines() {
        let text = "\n\n---\ntitle: Leading blank lines\n---\nflowchart LR\n  A --> B\n";
        assert_eq!(detect(text), Some(DiagramType::Flowchart));
        assert_eq!(title("\n\n---\ntitle: T\n---\npie\n\"a\": 1"), "T");
    }

    #[test]
    fn reads_the_front_matter_after_a_comment_line() {
        let text = "%% a comment\n---\ntitle: T\nconfig:\n  theme: forest\n---\npie\n  \"a\" : 1\n";
        assert_eq!(title(text), "T");
        assert_eq!(theme(text).as_deref(), Some("forest"));
    }

    #[test]
    fn reads_a_directive_above_the_fence() {
        let text =
            "%%{init: {\"theme\": \"forest\"}}%%\n---\ntitle: Commented\n---\npie\n  \"A\" : 40\n";
        assert_eq!(title(text), "Commented");
        assert_eq!(theme(text).as_deref(), Some("forest"));
    }

    #[test]
    fn a_directive_above_the_fence_wins_over_the_front_matter() {
        let text = "%%{init: {\"theme\": \"forest\"}}%%\n---\nconfig:\n  theme: dark\n---\npie\n\"a\": 1\n";
        assert_eq!(theme(text).as_deref(), Some("forest"));
    }

    #[test]
    fn reads_the_front_matter_after_several_comment_lines() {
        assert_eq!(
            title("%% one\n  %% two\n%%\n---\ntitle: T\n---\npie\n\"a\": 1"),
            "T"
        );
    }

    #[test]
    fn reads_the_front_matter_after_blank_lines_between() {
        let text = "\n%% one\n\n  \n%%{wrap}%%\n\n---\ntitle: T\n---\npie\n\"a\": 1";
        assert_eq!(title(text), "T");
    }

    #[test]
    fn reads_the_front_matter_after_crlf() {
        let text = "%% one\r\n%%{wrap}%%\r\n---\r\ntitle: T\r\n---\r\npie\r\n\"a\": 1";
        assert_eq!(title(text), "T");
    }

    #[test]
    fn reads_the_front_matter_after_a_bom_then_a_comment() {
        assert_eq!(
            title("\u{FEFF}%% one\n---\ntitle: T\n---\npie\n\"a\": 1"),
            "T"
        );
    }

    #[test]
    fn reads_the_front_matter_after_an_indented_fence() {
        assert_eq!(
            title("%% one\n  ---\n  title: T\n  ---\npie\n\"a\": 1"),
            "T"
        );
    }

    #[test]
    fn positions_after_the_front_matter_count_the_leading_lines() {
        let error = pie::parse("%% c\n---\ntitle: T\n---\npie\n\"a\": nope\n").unwrap_err();
        assert_eq!(error.line, 6);
    }
}

/// An indented opening fence closed only at column 0 starts a block that is skipped unread
/// (D864). Mermaid 12 rejected it for its Jison types.
mod indented_opening_fence_closed_at_column_0 {
    use super::*;

    #[test]
    fn skips_the_block_without_reading_it() {
        let text = "  ---\ntitle: Ignored\n---\nflowchart LR\n  A --> B\n";
        assert_eq!(detect(text), Some(DiagramType::Flowchart));
        assert_eq!(
            title("      ---\ntitle: \"Grades\"\n---\npie\n\"a\": 1\n"),
            ""
        );
    }

    #[test]
    fn does_not_read_invalid_yaml_inside_the_skipped_block() {
        assert_eq!(title("  ---\ntitle: [\n---\npie\n\"a\": 1\n"), "");
    }

    #[test]
    fn does_not_read_a_directive_inside_the_skipped_block() {
        let text = "  ---\n%%{init: {\"theme\": \"forest\"}}%%\n---\npie\n\"a\": 1\n";
        assert_eq!(theme(text), None);
    }

    #[test]
    fn skips_it_after_leading_lines_whose_directives_still_apply() {
        let text = "%%{init: {\"theme\": \"forest\"}}%%\n  ---\ntitle: x\n---\npie\n\"a\": 1\n";
        assert_eq!(theme(text).as_deref(), Some("forest"));
        assert_eq!(title(text), "");
    }

    /// The fence with the same indent closes it, and the `---` between them is the YAML's to
    /// judge: here it starts a second document, which is an error.
    #[test]
    fn still_reads_the_front_matter_when_a_fence_with_the_same_indent_comes_later() {
        let error =
            pie::parse("  ---\n  title: x\n---\n  y: 1\n  ---\npie\n\"a\": 1\n").unwrap_err();
        assert!(error.message.contains("invalid front matter"), "{error:?}");
    }

    #[test]
    fn stays_unclosed_when_the_only_other_fence_has_a_larger_indent() {
        assert_eq!(detect("  ---\ntitle: x\n    ---\npie\n"), None);
    }
}

/// A `---` right after the opening fence (D894, D940): with a later fence it is the YAML's
/// document marker, and without one it closes an empty front matter. Mermaid 12 rejected the
/// second form.
mod fence_after_the_opening_fence {
    use super::*;

    #[test]
    fn reads_the_block_to_the_later_fence() {
        let text = "---\n---\nconfig:\n  theme: forest\n---\nflowchart LR\n  A --> B\n";
        assert_eq!(theme(text).as_deref(), Some("forest"));
        assert_eq!(detect(text), Some(DiagramType::Flowchart));
    }

    #[test]
    fn stays_an_empty_block_when_no_fence_follows() {
        let text = "---\n---\npie\n  \"a\" : 1\n";
        assert_eq!(detect(text), Some(DiagramType::Pie));
        assert_eq!(title(text), "");
    }

    #[test]
    fn stays_an_empty_block_when_blank_lines_precede_the_fence_and_no_fence_follows() {
        let text = "---\n\n---\nflowchart LR\n  A --> B\n";
        assert_eq!(detect(text), Some(DiagramType::Flowchart));
    }

    #[test]
    fn reads_to_the_next_fence_when_only_blank_lines_precede_the_marker() {
        let text = "---\n\n---\nconfig:\n  theme: forest\n---\nflowchart LR\n  A --> B\n";
        assert_eq!(theme(text).as_deref(), Some("forest"));
    }

    #[test]
    fn closes_at_the_first_fence_after_the_marker_not_the_last() {
        let text = "---\n---\nconfig:\n  theme: forest\n---\nflowchart LR\n---\nmore";
        assert_eq!(theme(text).as_deref(), Some("forest"));
    }

    #[test]
    fn reads_three_fences_in_a_row_as_an_empty_document() {
        assert_eq!(title("---\n---\n---\npie\n\"a\": 1"), "");
    }

    #[test]
    fn closes_at_the_second_fence_when_a_yaml_comment_is_inside_the_first_block() {
        let text = "---\n# a comment\n---\nconfig:\n  theme: forest\n---\nflowchart LR\n";
        assert_eq!(detect(text), None);
    }
}

/// Tags, anchors and aliases are errors in Mermaid 13's YAML reader, which js-yaml in Mermaid 12
/// accepted.
mod yaml_properties {
    use super::*;

    #[test]
    fn an_anchor_in_the_front_matter_is_an_error() {
        let error = config::read("---\nconfig: &c\n  theme: dark\n---\nflowchart LR\n  A --> B\n")
            .unwrap_err();
        assert!(
            error
                .message
                .contains("tags, anchors and aliases (`!`, `&`, `*`) are not supported"),
            "{error:?}"
        );
        assert_eq!((error.line, error.column), (2, 9));
    }

    #[test]
    fn an_alias_or_a_tag_in_the_front_matter_is_an_error() {
        assert!(pie::parse("---\na: &x 1\ntitle: *x\n---\npie\n\"a\": 1").is_err());
        assert!(pie::parse("---\ntitle: !!str T\n---\npie\n\"a\": 1").is_err());
    }
}

/// `%%{…}%%` directives as Mermaid 13 reads them.
mod directives {
    use super::*;

    #[test]
    fn matches_directive_names_exactly() {
        let text = "%%{reinit: {\"theme\": \"dark\"}}%%\nflowchart LR\n  A --> B\n";
        assert_eq!(theme(text), None);
        let text = "%%{initialize: {\"theme\": \"dark\"}}%%\nflowchart LR\n  A --> B\n";
        assert_eq!(theme(text).as_deref(), Some("dark"));
    }

    #[test]
    fn drops_only_the_invalid_directive() {
        let text =
            "%%{init: {\"theme\": \"dark\"}}%%\n%%{init: {bad json}}%%\nflowchart LR\n  A --> B\n";
        assert_eq!(theme(text).as_deref(), Some("dark"));
    }
}
