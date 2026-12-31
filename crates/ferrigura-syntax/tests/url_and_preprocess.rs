//! Public integration tests for URL sanitization (`ferrigura_syntax::url`) and preprocessing
//! (`ferrigura_syntax::preprocess` + diagram comment/front-matter handling).

use ferrigura_syntax::preprocess;
use ferrigura_syntax::url::{
    SecurityLevel, format_url, guard_image_url, guard_url, resolve_url_entity_placeholders,
    sanitize_url,
};

#[test]
fn security_level_parses_all_config_values() {
    assert_eq!(SecurityLevel::from_config("strict"), SecurityLevel::Strict);
    assert_eq!(
        SecurityLevel::from_config("antiscript"),
        SecurityLevel::Antiscript
    );
    assert_eq!(
        SecurityLevel::from_config("sandbox"),
        SecurityLevel::Sandbox
    );
    assert_eq!(SecurityLevel::from_config("loose"), SecurityLevel::Loose);
    assert_eq!(SecurityLevel::from_config("custom"), SecurityLevel::Other);
    assert!(SecurityLevel::Loose.is_loose());
    assert!(!SecurityLevel::Strict.is_loose());
}

#[test]
fn url_sanitization_handles_placeholders_ports_ipv4_schemes_and_obfuscations() {
    assert_eq!(format_url("   ", false), None);
    assert_eq!(
        format_url("  javascript:alert(1)  ", true),
        Some("javascript:alert(1)".to_owned())
    );

    // Same-document fragments with literal # and Mermaid entity placeholders, including nested overflow.
    assert_eq!(
        format_url("#section-1", false),
        Some("#section-1".to_owned())
    );
    assert_eq!(
        format_url("#35;frag\x01", false),
        Some("#35;frag".to_owned())
    );
    let deep_frag = format!("#%{}61", "25".repeat(12));
    assert_eq!(
        format_url(&deep_frag, false),
        Some("about:blank".to_owned())
    );

    // HTTP/HTTPS URL with Mermaid entity placeholders + explicit port/colon to exercise
    // restore_http_tokens_by_component across userinfo, path, query, and fragment.
    let placeholder_url = "https://user#59;name@example.com:8080/a#59;b?k=#59;&v=1:2#f#59;";
    let formatted = format_url(placeholder_url, false).expect("sanitized placeholder url");
    assert!(formatted.starts_with("https://"), "{formatted}");
    assert!(formatted.contains(":8080/"), "{formatted}");

    let http_placeholder = "http://example.com:80/pﬂ°°59¶ß?q=ﬂ°°59¶ß#hﬂ°°59¶ß";
    let http_formatted = format_url(http_placeholder, false).expect("http placeholder url");
    assert!(http_formatted.starts_with("http://"), "{http_formatted}");

    // Relative URLs with scheme-like delimiters, percent-encoding preservation, and invalid schemes.
    assert_eq!(
        format_url("./docs/page:1?a=1%26b=2", false),
        Some("./docs/page:1?a=1%26b=2".to_owned())
    );
    assert_eq!(
        format_url("https://example.com/a%2Fb?x=1%26y=2", false),
        Some("https://example.com/a%2Fb?x=1%26y=2".to_owned())
    );
    assert_eq!(
        format_url("https://0x7f.0.0.1/path", false),
        Some("https://127.0.0.1/path".to_owned())
    );
    assert_eq!(
        format_url("https://0177.0.0.1/path", false),
        Some("https://127.0.0.1/path".to_owned())
    );
    assert_eq!(
        format_url("https://[::1]/path", false),
        Some("https://[::1]/path".to_owned())
    );
    assert_eq!(
        format_url("https://example.com/has space\"<>`", false),
        Some("https://example.com/has%20space%22%3C%3E%60".to_owned())
    );

    // Unsafe schemes and invalid URLs fail closed to about:blank.
    for bad in [
        "javascript:alert(1)",
        "java\tscript:alert(1)",
        "&#106;avascript:alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html,<script>alert(1)</script>",
        "https://example.com:99999/badport",
        "https://[invalid-ipv6]/",
        "http://256.256.256.256/",
    ] {
        assert_eq!(sanitize_url(bad), "about:blank", "input={bad:?}");
    }

    // guard_url and guard_image_url: allowed schemes, safe raster data:image, blocked svg+xml & active schemes.
    assert_eq!(
        guard_url("https://example.com/a.png", false),
        "https://example.com/a.png"
    );
    assert_eq!(
        guard_url("mailto:user@example.com", false),
        "mailto:user@example.com"
    );
    assert_eq!(guard_url("javascript:alert(1)", false), "about:blank");
    assert_eq!(
        guard_url("javascript:alert(1)", true),
        "javascript:alert(1)"
    );
    assert_eq!(
        guard_image_url("data:image/png;base64,AAAA", false),
        "data:image/png;base64,AAAA"
    );
    assert_eq!(
        guard_image_url("data:image/svg+xml,<svg/>", false),
        "about:blank"
    );
    assert_eq!(
        guard_image_url("data:image/svg+xml,<svg/>", true),
        "data:image/svg+xml,<svg/>"
    );
    assert_eq!(guard_image_url("javascript:alert(1)", false), "about:blank");
    assert_eq!(
        resolve_url_entity_placeholders("https://example.com/a#59;b?c=ﬂ°°59¶ß"),
        "https://example.com/a#59;b?c=;"
    );
}

#[test]
fn a_flowchart_text_loses_its_comment_lines() {
    let text = "\n%% a comment\nflowchart LR\n\n\n  %% another\n  A --> B %% stays\n%%{init: {}}%%";
    assert_eq!(
        ferrigura_syntax::flowchart::clean_comments(text),
        "flowchart LR\n  A --> B %% stays\n%%{init: {}}%%"
    );
}

#[test]
fn preprocess_covers_front_matter_utf16_errors_comments_and_diagram_scanners() {
    // Leading "---" that is NOT a closed front matter block returns Prepared untouched.
    let unclosed = preprocess::prepare("---\nflowchart TD\nA --> B\n").expect("unclosed fence");
    assert_eq!(ferrigura_syntax::detect_prepared(&unclosed), None);

    // Non-mapping front matter (sequence) yields empty front_matter fields.
    let seq_fm = preprocess::prepare("---\n- a\n- b\n---\npie\n  \"A\" : 1\n").expect("seq fm");
    assert_eq!(
        ferrigura_syntax::detect_prepared(&seq_fm),
        Some(ferrigura_syntax::DiagramType::Pie)
    );

    // Indented front matter error with non-ASCII / astral character exercises utf16_offset_to_chars + indent_offset.
    let bad_fm = "  ---\n  title: \"😀 \\q\"\n  ---\npie\n  \"A\" : 1\n";
    let err = preprocess::prepare(bad_fm).unwrap_err();
    assert!(err.message.contains("invalid front matter"), "{err:?}");
    assert!(err.line >= 2, "{err:?}");
    assert!(err.column > 2, "{err:?}");

    // Exercise stateDiagram comment/note/accDescr/quotes/backticks scanner paths in preprocess.
    let state_src = "\
stateDiagram-v2
  accTitle: State Title
  accDescr {
    Multi-line %% not a comment inside accDescr
    description line
  }
  %% full line comment
  state \"Label %% inside quotes\" as S1
  state `Backtick %% text` as S2
  note right of S1
    note body %% kept
  end note
  note left of S2 : inline note
  state Composite {
    [*] --> Inner
    %% comment inside composite
    Inner --> [*]
  }
  S1 --> S2 : go %% trailing comment
";
    let parsed_state = ferrigura_syntax::parse(state_src).expect("parse state");
    assert!(matches!(parsed_state, ferrigura_syntax::Diagram::State(_)));

    // Exercise classDiagram class body braces, accDescr block, quotes, backticks, and comments.
    let class_src = "\
classDiagram
  accDescr {
    Class diagram %% inside accDescr
  }
  %% comment line
  class Animal {
    +String name
    %% comment in class body
    +speak() void
  }
  class Q[\"Quoted %% Name\"]
  Animal <|-- Q
";
    let parsed_class = ferrigura_syntax::parse(class_src).expect("parse class");
    assert!(matches!(parsed_class, ferrigura_syntax::Diagram::Class(_)));

    // Exercise flowchart directives, unbalanced directive text, accDescr block, and comments.
    let fc_src = "\
%%{init: {'theme': 'base'}}%%
%% comment before header
flowchart TD
  accDescr {
    Flowchart %% description
  }
  A[\"a %% b\"] --> B[`c %% d`]
  %% trailing comment
";
    let parsed_fc = ferrigura_syntax::parse(fc_src).expect("parse flowchart");
    assert!(matches!(parsed_fc, ferrigura_syntax::Diagram::Flowchart(_)));

    // Exercise erDiagram, sequenceDiagram, gantt, mindmap, quadrantChart, xychart with comments & accDescr.
    let er_src = "\
erDiagram
  accDescr {
    ER %% block
  }
  %% comment
  CUSTOMER ||--o{ ORDER : \"places %% order\"
";
    assert!(ferrigura_syntax::parse(er_src).is_ok());

    let seq_src = "\
sequenceDiagram
  accDescr {
    Sequence %% block
  }
  %% comment
  Alice->>Bob: Hello %% not a comment
";
    assert!(ferrigura_syntax::parse(seq_src).is_ok());

    // Trigger preprocess.rs multiline scanners across encode_entities + remap_encoded_error:
    // stateDiagram-v2 with notes (floating, right/left of inline & block), pending accTitle/accDescr
    // on next line, accDescr block, classDef with semicolon CSS, quotes, comments, and a parse
    // error on the final line containing `#` entities so remap_encoded_error walks every line.
    let state_err_src = "\
stateDiagram-v2
  accTitle
  : Pending state title
  accDescr
  {
    Pending multiline accDescr #amp;
  }
  accDescr { Single line accDescr }
  accDescr : Single line plain accDescr
  %% comment line
  note \"floating note\" as N1
  note right of S1 : inline note
  note left of S1
    multiline note body
    end note
  classDef red fill:#f00;color:#fff;
  state \"quoted\" as Q1
  S1 --> S2 : label #amp;
  S1 --> S2; accDescr { inline block #amp; }
  S1 --> S2; accTitle: inline title #amp;
  S1 --> S2; accTitle
  : after semi pending
  note \"err #amp; #65; #123456;\" broken
";
    let err = ferrigura_syntax::parse(state_err_src).unwrap_err();
    assert!(err.line >= 18, "unexpected error line: {err}");

    // Also exercise malformed state note headers during encode_entities + remap_encoded_error.
    for bad_note in [
        "stateDiagram-v2\n  note \"floating\" broken #amp;\n",
        "stateDiagram-v2\n  note right of #amp;\n",
        "stateDiagram-v2\n  note bare #amp;\n",
    ] {
        assert!(ferrigura_syntax::parse(bad_note).is_err());
    }

    // Same for classDiagram: class body depth with nested braces, backticks, quotes, style hex,
    // and an error on a line with `#` entities so remap_encoded_error walks every line.
    let class_err_src = "\
classDiagram
  accTitle
  : Pending class title
  accDescr
  {
    Multiline class desc
  }
  class Outer {
    +String name
    +nested()
  }
  class `BacktickClass`
  class Q[\"Quoted\"]
  style Outer fill:#123456;
  classDef blue fill:#00f;
  Outer --> #amp; #65; (((
";
    let err = ferrigura_syntax::parse(class_err_src).unwrap_err();
    assert!(err.line >= 14, "unexpected error line: {err}");

    // Trigger encode_entities color semicolon dropping with non-hex entities inside CSS values
    // and decode_entities on all placeholder kinds.
    let fc_hex = "\
flowchart TD
  A[\"a #amp; b #65;\"] --> B[ok]
  style A fill:#123456;
  classDef c1 fill:#abcdef,color:#111;
  class A c1
";
    ferrigura_syntax::parse(fc_hex).expect("parse flowchart hex");
    assert_eq!(
        ferrigura_syntax::preprocess::decode_entities("ﬂ°°65¶ß ﬂ°amp¶ß"),
        "&#65; &amp;"
    );
    assert_eq!(
        ferrigura_syntax::preprocess::decode_entities("plain text"),
        "plain text"
    );
}

#[test]
fn url_sink_percent_utf8_radix_entities_and_placeholders() {
    use ferrigura_syntax::url::{format_url, guard_url, sanitize_url};

    // Exercise preserve_encoded_url, normalize_http_with_tokens, sink_entity_at (0x/0o/0b/dec),
    // decode_utf8_percent_at (2/3/4-byte UTF-8 and invalid continuations), and fragment checks.
    for url in [
        "http://example.com/a%26b?x=1%2F2#frag",
        "http:example.com/a%26b",
        "http://userﬂ°°59¶ß@example.com/pﬂ°°59¶ß?q=ﬂ°amp¶ß#fﬂ°°35¶ß",
        "http:example.com/pﬂ°°59¶ß?q=ﬂ°amp¶ß#fﬂ°°35¶ß",
        "mailto:user@example.com?subject=a%26b",
        "docs/a%26b/page.html",
        "./local/%C3%A9/%E2%82%AC/%F0%9F%98%80",
        "path/%C3a/%C3%20/%80/end",
        "notes&#x3a;item",
        "notes&#0x3a;item",
        "notes&#0o72;item",
        "notes&#0b111010;item",
        "notes&#58;item",
        "notes&#x;item",
        "a%20#58;frag",
        "a%26#58;frag",
        "javascript&#0o72;alert(1)",
        "javascript&#0b111010;alert(1)",
        "javascript&#0x3a;alert(1)",
    ] {
        let _ = guard_url(url, false);
        let _ = format_url(url, false);
        let _ = sanitize_url(url);
    }
    assert_eq!(guard_url("javascript&#0x3a;alert(1)", false), "about:blank");
    assert_eq!(guard_url("javascript&#0o72;alert(1)", false), "about:blank");
    assert_eq!(
        guard_url("javascript&#0b111010;alert(1)", false),
        "about:blank"
    );
    assert_eq!(
        format_url("http://example.com/a%26b", false).as_deref(),
        Some("http://example.com/a%26b")
    );
    assert_eq!(
        format_url("mailto:user@example.com?subject=a%26b", false).as_deref(),
        Some("mailto:user@example.com?subject=a%26b")
    );
    assert_eq!(
        format_url("http:example.com/a%26b", false).as_deref(),
        Some("http://example.com/a%26b")
    );
}

#[test]
fn html_sanitizer_covers_overflow_depth_plaintext_legacy_entities_and_uri_attrs() {
    use ferrigura_syntax::sanitize::{
        decode_attribute_references, decode_references, sanitize_text,
    };

    // Deep nesting past MAX_DEPTH (256) exercises overflow tag tracking (allowed, forbidden,
    // wrong-namespace `<svg><p>`, and closing tags inside overflow).
    let open_divs = "<div>".repeat(260);
    let close_divs = "</div>".repeat(260);
    let deep = format!(
        "{open_divs}<span>kept</span><script>alert(1)</script><style>body{{}}</style><svg><p>ns</p></svg>{close_divs}"
    );
    let cleaned = sanitize_text(&deep);
    assert!(cleaned.contains("kept"));
    assert!(!cleaned.contains("alert(1)"));
    assert!(!cleaned.contains("body{}"));

    // `<plaintext>` is in DOMPurify's FORBID_CONTENTS, so it is dropped with its raw tail.
    assert_eq!(sanitize_text("<plaintext><b>raw</b>"), "");
    assert_eq!(sanitize_text("</br>"), "<br>");
    assert_eq!(decode_references("&copy"), "©");
    assert_eq!(decode_attribute_references("&copy=1"), "&copy=1");
    assert_eq!(decode_attribute_references("&copy "), "© ");

    // URI attributes: allowed schemes, data: on img vs blocked on a, empty href, relative path.
    let img = sanitize_text("<img src=\"data:image/png;base64,AA==\">");
    assert!(img.contains("data:image/png;base64,AA=="));
    let blocked = sanitize_text("<a href=\"javascript:alert(1)\">bad</a>");
    assert!(!blocked.contains("javascript:"));
    let mail = sanitize_text("<a href=\"mailto:a@b.com\">m</a>");
    assert!(mail.contains("mailto:a@b.com"));
    let empty_href = sanitize_text("<a href=\"\">e</a>");
    assert!(empty_href.contains("href=\"\""));
    let rel = sanitize_text("<a href=\"/docs/page\">r</a><a href=\"sub/page\">s</a>");
    assert!(rel.contains("/docs/page"));
    assert!(rel.contains("sub/page"));

    // Mermaid HTML sanitizer strips style tags and supports data-*/aria-* attributes.
    let m = sanitize_text(
        "<div data-x=\"1\" aria-label=\"ok\" onclick=\"evil()\"><style>x{}</style><b>hi</b></div>",
    );
    assert!(m.contains("data-x=\"1\""));
    assert!(m.contains("aria-label=\"ok\""));
    assert!(!m.contains("onclick"));
    assert!(!m.contains("<style"));
}

/// The column of an error is the one of the written text, where `#amp;` is 5 characters, whatever
/// an `accDescr` block before it holds.
#[test]
fn an_error_after_an_acc_descr_block_has_the_column_of_the_text() {
    for start in ["accDescr {", "A --> B; accDescr {", "accDescr\n  {"] {
        let text = format!(
            "stateDiagram-v2\n  {start}\n    a \"draft\n  }}\n  note \"a #amp; b\" broken\n"
        );
        let error = ferrigura_syntax::parse(&text).expect_err(start);
        let (line, column) = (4 + start.lines().count(), "  note \"a #amp; b\"".len() + 1);
        assert_eq!((error.line, error.column), (line, column), "{error}");
    }
}
