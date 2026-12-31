//! The YAML diagram: the specs of Mermaid 13's parser (`packages/diagram-json/src/parser/
//! {yaml,yaml-statements,yaml-reader/anchors}.spec.ts`), and what ferrigura adds to them. The rules
//! are in `docs/diagrams/yaml.md`.

use std::fmt::Write as _;

use ferrigura_model::json::{JsonContent, JsonDiagram, JsonTarget, JsonValue, JsonView};
use ferrigura_syntax::json::yaml;
use ferrigura_syntax::preprocess::prepare;
use ferrigura_syntax::{Diagram, DiagramType, ParseError, config, detect, prepare_and_detect};

fn read(text: &str) -> (JsonDiagram, Vec<String>) {
    let prepared = prepare(text).expect("the front matter is valid");
    yaml::parse_prepared_with_warnings(&prepared).unwrap_or_else(|error| panic!("{text}\n{error}"))
}

fn error(text: &str) -> ParseError {
    match yaml::parse(text) {
        Err(error) => error,
        Ok(diagram) => panic!("{text}\nparses as {}", shown(&diagram.root)),
    }
}

/// A document on one line: `|` stands before the text of a literal block, `=` between an alias and
/// the copy that it has, `@` between an alias and the number of its target, and `.class` or `style`
/// after a value that a statement names.
fn shown(value: &JsonValue) -> String {
    let mut out = content(&value.content);
    for class in &value.classes {
        let _ = write!(out, " .{class}");
    }
    for style in &value.styles {
        let _ = write!(out, " {style}");
    }
    match value.view {
        Some(JsonView::Collapsed) => out.push_str(" -"),
        Some(JsonView::Expanded) => out.push_str(" +"),
        None => {}
    }
    out
}

fn content(content: &JsonContent) -> String {
    match content {
        JsonContent::Null => "null".to_owned(),
        JsonContent::Boolean(flag) => flag.to_string(),
        JsonContent::Number(text) => text.clone(),
        JsonContent::String(text) => format!("{text:?}"),
        JsonContent::Literal(text) => format!("|{text:?}"),
        JsonContent::Array(items) => {
            let items: Vec<String> = items.iter().map(shown).collect();
            format!("[{}]", items.join(", "))
        }
        JsonContent::Object(members) => {
            let members = members
                .iter()
                .map(|member| format!("{}: {}", member.key, shown(&member.value)));
            format!("{{{}}}", members.collect::<Vec<_>>().join(", "))
        }
        JsonContent::Alias(alias) => {
            let target = match &alias.target {
                JsonTarget::Content(copy) => format!("={}", self::content(copy)),
                JsonTarget::Value(number) => format!("@{number}"),
                JsonTarget::Key => String::new(),
            };
            format!("*{}{target}", alias.name)
        }
    }
}

fn document(text: &str) -> String {
    let (diagram, warnings) = read(&format!("yaml\n{text}"));
    assert_eq!(warnings, Vec::<String>::new(), "{text}");
    shown(&diagram.root)
}

#[test]
fn the_header_is_a_word_of_its_own() {
    for text in [
        "yaml\na: 1",
        "yaml-beta\na: 1",
        "  yaml  \na: 1",
        "---\ntitle: T\n---\nyaml\na: 1",
        "%%{init: {\"theme\": \"dark\"}}%%\nyaml\na: 1",
        "%% comment\nyaml-beta\na: 1",
        "yaml %% comment\na: 1",
        "yaml\r\na: 1\r\n",
    ] {
        assert_eq!(detect(text), Some(DiagramType::Yaml), "{text}");
        assert_eq!(shown(&read(text).0.root), "{a: 1}", "{text}");
    }
    for text in [
        "a: 1",
        "yamlx\na: 1",
        "yaml-betas\na: 1",
        "YAML\na: 1",
        "yaml_x\na: 1",
    ] {
        assert_eq!(detect(text), None, "{text}");
    }
    assert!(matches!(
        ferrigura_syntax::parse("yaml\na: 1"),
        Ok(Diagram::Yaml(_))
    ));
    let error = error("json\n{}");
    assert_eq!(error.message, "Expected `yaml` or `yaml-beta`, got `json`.");
}

#[test]
fn a_document_is_read_as_yaml() {
    for (text, expected) in [
        (
            "name: Apple\ncalories: 52\nripe: true\norigin: null\n",
            r#"{name: "Apple", calories: 52, ripe: true, origin: null}"#,
        ),
        (
            "# top comment\nservices:\n  web:\n    image: \"nginx\" # inline comment\n    ports: [80, 443]\n  \"first name\": 'it''s ok'\n  1: { nested: [true, false, ~, 1.0] }\n  emptyObj: {}\n  emptyArr: []\n  emptyVal:",
            r#"{services: {web: {image: "nginx", ports: [80, 443]}, first name: "it's ok", 1: {nested: [true, false, null, 1.0]}, emptyObj: {}, emptyArr: [], emptyVal: null}}"#,
        ),
        ("- a\n- 2\n- { x: true }\n", r#"["a", 2, {x: true}]"#),
        ("\"alone\"", r#""alone""#),
        ("plain text", r#""plain text""#),
        ("42", "42"),
        ("true", "true"),
        ("~", "null"),
        ("---\na: 1\n...\n# done\n", "{a: 1}"),
        ("--- # start\na: 1\n... # end\n", "{a: 1}"),
        (
            "  ---\n  services:\n    web: nginx\n",
            r#"{services: {web: "nginx"}}"#,
        ),
        ("---\n  a: 1\n...\n", "{a: 1}"),
        ("  ---\n    a: 1\n  ...\n", "{a: 1}"),
        ("  ---\na: 1\nb: 2\n", "{a: 1, b: 2}"),
        (
            "a: ?x\nb: { ?: 1 }\nc: \"hello ? world\"\nd: x ? y\ne: foo!bar\nf: hello\n  ? world\ng: |\n  ? in block\n  ---\n  !tag\n---foo: 1\n...bar: 2\n---#baz: 3\n",
            r#"{a: "?x", b: {?: 1}, c: "hello ? world", d: "x ? y", e: "foo!bar", f: "hello ? world", g: |"? in block\n---\n!tag\n", ---foo: 1, ...bar: 2, ---#baz: 3}"#,
        ),
        (
            "clip: |\n  line 1\n  line 2\nstrip: |-\n  line 1\n  line 2\nkeep: |+\n  line 1\n\nindented: |2\n    two spaces\nfolded: >\n  joined\n  line\nfoldedStrip: >-\n  single\n  line\nquoted: \"a\\nb\"\n",
            r#"{clip: |"line 1\nline 2\n", strip: |"line 1\nline 2", keep: |"line 1\n\n", indented: |"  two spaces\n", folded: "joined line\n", foldedStrip: "single line", quoted: "a\nb"}"#,
        ),
        ("a:\n- 1\n- 2\nb: 3", "{a: [1, 2], b: 3}"),
        ("- - 1\n  - 2\n- a: 1\n  b: 2", "[[1, 2], {a: 1, b: 2}]"),
        ("[a: 1, b]", r#"[{a: 1}, "b"]"#),
        (
            "a: 100%% sure\nb: '%% x'",
            r#"{a: "100%% sure", b: "%% x"}"#,
        ),
        ("<<: 1\n__proto__: 2", "{<<: 1, __proto__: 2}"),
        // A no-break space is text.
        (
            "a: &x \u{a0}1\n\u{a0}c: \u{a0}",
            "{a: \"\\u{a0}1\", \u{a0}c: \"\\u{a0}\"}",
        ),
    ] {
        assert_eq!(document(text), expected, "{text}");
    }
}

#[test]
fn a_number_stays_as_written() {
    let text = "float: 1.0 # trailing comment\nsci: 1e3\nnegSci: -2.5E-4\nhex: 0x1F\noct: 0o755\nbin: 0b1010\nnegZero: -0\ninf: .inf\nnegInf: -.Inf\nposInf: +.INF\nnan: .nan\ncapNan: .NaN\nflow: [1.0, 0x1F, .inf]\nbools: [true, True, TRUE, false, False, FALSE]\nnulls: [null, Null, NULL, ~]\nleadingZero: 0123\nempty:\nstrings: [\"1.0\", 'true', \"null\", 1.2.3, 1_000, Infinity, NaN, yes]\n";
    assert_eq!(
        document(text),
        r#"{float: 1.0, sci: 1e3, negSci: -2.5E-4, hex: 0x1F, oct: 0o755, bin: 0b1010, negZero: -0, inf: .inf, negInf: -.Inf, posInf: +.INF, nan: .nan, capNan: .NaN, flow: [1.0, 0x1F, .inf], bools: [true, true, true, false, false, false], nulls: [null, null, null, null], leadingZero: 0123, empty: null, strings: ["1.0", "true", "null", "1.2.3", "1_000", "Infinity", "NaN", "yes"]}"#
    );
}

#[test]
fn a_key_is_its_text() {
    for (text, expected) in [
        ("1.0: a\n~: b\nTrue : c", r#"{1.0: "a", ~: "b", True: "c"}"#),
        ("\"a\\tb\": 1\n'it''s': 2", "{a\tb: 1, it's: 2}"),
        (
            "{ [1, 2]: a, {b: 1} : c, : d }",
            r#"{[1, 2]: "a", {b: 1}: "c", null: "d"}"#,
        ),
        (
            "s: &s text\nn: &n 0x1F\nb: &b True\nz: &z\nc: &c [1]\n*s : 1\n*n : 2\n*b : 3\n*z : 4\n*c : 5",
            r#"{s: "text", n: 0x1F, b: true, z: null, c: [1], text: 1, 0x1F: 2, true: 3, null: 4, *c: 5}"#,
        ),
        ("&k name: 1\ncopy: *k", r#"{name: 1, copy: *k="name"}"#),
    ] {
        assert_eq!(document(text), expected, "{text}");
    }
}

#[test]
fn an_alias_names_its_target_or_copies_it() {
    for (text, expected) in [
        (
            "services:\n  db: &db\n    image: postgres\n  replica: *db\n  ports: &p [5432]\n  samePorts: *p\n",
            r#"{services: {db: {image: "postgres"}, replica: *db@2, ports: [5432], samePorts: *p@5}}"#,
        ),
        (
            "&root\nnode: &self\n  label: head\n  next: *self\n  up: *root\n",
            r#"{node: {label: "head", next: *self@1, up: *root@0}}"#,
        ),
        (
            "s: &s hello\nn: &n 0x1F\nb: &b true\nz: &z ~\nlit: &l |\n  line 1\n  line 2\nuse: [*s, *n, *b, *z, *l]\n",
            r#"{s: "hello", n: 0x1F, b: true, z: null, lit: |"line 1\nline 2\n", use: [*s="hello", *n=0x1F, *b=true, *z=null, *l=|"line 1\nline 2\n"]}"#,
        ),
        (
            "a: &x\n  v: 1\nfirst: *x\nb: &x\n  v: 2\nsecond: *x\nc: &x 3\nthird: *x\n",
            "{a: {v: 1}, first: *x@1, b: {v: 2}, second: *x@4, c: 3, third: *x=3}",
        ),
        (
            "a: &x\n  b: &x 2\n  inner: *x\nafter: *x\n",
            "{a: {b: 2, inner: *x=2}, after: *x=2}",
        ),
        (
            "- &m\n  x: 1\n- *m\n- &s\n  - a\n- *s\n- &e\n- *e\n",
            r#"[{x: 1}, *m@1, ["a"], *s@4, null, *e=null]"#,
        ),
        ("a:\n  &x  # note\nb: *x\n", "{a: null, b: *x=null}"),
        ("&root\n- 1\n- *root\n", "[1, *root@0]"),
        ("&root hello\n", r#""hello""#),
        (
            "k:\n  &a\n  x: 1\n  self: *a\no: *a\n",
            "{k: {x: 1, self: *a@1}, o: *a@1}",
        ),
        (
            "m: &m { a: &x 1, b: *x, c: &e, d: *e, self: *m }\ns: &s [ &y \"hi\", *y, &z, *z, *s ]\ncompact: &c{ k: &v[1, 2], copy: *v }\nuseC: *c\n",
            r#"{m: {a: 1, b: *x=1, c: null, d: *e=null, self: *m@1}, s: ["hi", *y="hi", null, *z=null, *s@7], compact: {k: [1, 2], copy: *v@14}, useC: *c@13}"#,
        ),
        // An empty collection has no box, so its alias has a copy.
        (
            "a: &a {}\nb: &b []\nc: [*a, *b]",
            "{a: {}, b: [], c: [*a={}, *b=[]]}",
        ),
        // The value of an anchor can be on the next line, also when it is no block.
        (
            "a: &x\n  [1]\nb: *x\nc: &y\n  {d: *y,\n   e: *x}\nf: *y\ng: &z\n  \"t\"\nh: *z",
            r#"{a: [1], b: *x@1, c: {d: *y@4, e: *x@1}, f: *y@4, g: "t", h: *z="t"}"#,
        ),
        (
            "a: &x\n  |-\n    b\nc: *x\nd:\n- &y\n  # note\n  >-\n  e\n- *y",
            r#"{a: |"b", c: *x=|"b", d: ["e", *y="e"]}"#,
        ),
        ("&root\n{self: *root}", "{self: *root@0}"),
        ("&root\n[&a\n [1], *root, *a]", "[[1], *root@0, *a@1]"),
        (
            "- &a\n  [&a [1], *a]\n- *a\n- &b\n  []\n- *b",
            "[[[1], *a@2], *a@2, [], *b=[]]",
        ),
        (
            "a: &x\n  &y b: *x\nc: &z\n  {b: *z}: *z\nd: [*x, *y, *z]",
            r#"{a: {b: *x@1}, c: {{b: *z}: *z@3}, d: [*x@1, *y="b", *z@3]}"#,
        ),
        // What stands in a key has no place in the document.
        ("{ [&a [1]]: 1, b: *a }", "{[&a [1]]: 1, b: *a}"),
        ("&k [a, b]: 1\nc: *k", "{[a, b]: 1, c: *k}"),
        (
            "- &k {a: 1}: 2\n  b: *k\n- c:\n    &q [] : *q\n- &s [3]\n- *s",
            "[{{a: 1}: 2, b: *k}, {c: {[]: *q=[]}}, [3], *s@7]",
        ),
        (
            "&k a: &v {b: 1}\nc: &w\n  &q d: *v\ne: [*k, *q, *w]",
            r#"{a: {b: 1}, c: {d: *v@1}, e: [*k="a", *q="d", *w@3]}"#,
        ),
    ] {
        assert_eq!(document(text), expected, "{text}");
    }
}

#[test]
fn a_repeated_key_is_a_warning() {
    let (diagram, warnings) = read("yaml\na: &first\n  v: 1\nb: { k: 10, k : 20 }\na: *first\n");
    assert_eq!(
        shown(&diagram.root),
        "{a: {v: 1}, b: {k: 10, k: 20}, a: *first@1}"
    );
    let warnings: Vec<&str> = warnings.iter().map(|text| &text[..32]).collect();
    assert_eq!(
        warnings,
        [
            "the key \"k\" is used more than on",
            "the key \"a\" is used more than on"
        ]
    );
}

#[test]
fn a_text_without_a_document_is_an_error_at_its_end() {
    for text in [
        "yaml",
        "yaml-beta\n",
        "\n\n  yaml  \n\n",
        "yaml\n# comment only\n",
        "yaml\n---\n",
        "yaml\n...\n",
        "yaml\n---\n...\n",
        "yaml\n---\n# comment\n...\n",
        "  yaml\n  ---\n  ...\n",
        "yaml\ndirection TB\n",
    ] {
        let found = error(text);
        assert_eq!(
            found.message, "Invalid YAML: expected a YAML value, got the end of the text.",
            "{text}"
        );
        let end = text.rsplit('\n').next().unwrap_or_default().len() + 1;
        let line = text.matches('\n').count() + 1;
        assert_eq!((found.line, found.column), (line, end), "{text}");
    }
}

/// The error of the document, without its prefix, and its place.
#[track_caller]
fn check_errors(cases: &[(&str, (usize, usize), &str)]) {
    for (text, place, message) in cases {
        let found = error(text);
        assert_eq!((found.line, found.column), *place, "{text}\n{found}");
        assert_eq!(found.message, format!("Invalid YAML: {message}."), "{text}");
    }
}

const SECOND: &str = "a YAML diagram holds a single document";
const COMPLEX: &str = "complex (`?`) mapping keys are not supported";
const TAGS: &str = "tags (`!`) are not supported";
const INDENTATION: &str = "bad indentation of a mapping entry";
const TAB: &str = "tab characters must not be used in indentation";
const AFTER_START: &str = "start the YAML document on the next line after `---`";
const AFTER_END: &str = "unexpected content after `...`";

#[test]
fn the_first_problem_of_the_document_is_an_error_at_its_place() {
    let open = "this `[` is never closed with `]`";
    let brace = "this `{` is never closed with `}`";
    check_errors(&[
        ("yaml\na: [1, 2", (2, 4), open),
        ("yaml\na:\n  b: 1\n c: 2", (4, 2), INDENTATION),
        ("yaml\n\ta: 1", (2, 1), TAB),
        ("  yaml\n  a: 1\nb: 2", (3, 1), INDENTATION),
        ("---\ntitle: T\n---\nyaml\na: [1", (5, 4), open),
        ("yaml\na: !str 1", (2, 4), TAGS),
        ("yaml\na: !tag\n  x: 1", (2, 4), TAGS),
        ("yaml\n'a''b': !tag\n  x: 1", (2, 9), TAGS),
        (
            "yaml\na: \"hello\n  !not-a-tag\"\n  bad: 1",
            (4, 3),
            INDENTATION,
        ),
        ("yaml\n!str a: 1", (2, 1), TAGS),
        ("yaml\n[ !tag 1 ]", (2, 3), TAGS),
        (
            "yaml\nreplica: *db",
            (2, 10),
            "no value before this alias has the anchor `&db`",
        ),
        (
            "yaml\nreplica: *db\n  x: 1",
            (2, 10),
            "no value before this alias has the anchor `&db`",
        ),
        (
            "yaml\ndb: &db\n  a: 1\nreplica: *db\n  x: 1",
            (5, 3),
            INDENTATION,
        ),
        (
            "yaml\na: &x &y 1",
            (2, 7),
            "duplication of an anchor property",
        ),
        (
            "yaml\na: &x 1\nb: &y *x",
            (3, 7),
            "an alias cannot have an anchor of its own",
        ),
        (
            "yaml\na: &x 1\nb: &y\n  *x\nc: *y",
            (4, 3),
            "an alias cannot have an anchor of its own",
        ),
        (
            "yaml\na: &x\n  &y [1]",
            (3, 3),
            "duplication of an anchor property",
        ),
        (
            "yaml\na: &x\n  &y 1\nb: 2",
            (3, 3),
            "duplication of an anchor property",
        ),
        ("yaml\na: 1\n---\nb: 2", (3, 1), SECOND),
        ("yaml\na: 1\n--- b: 2", (3, 1), SECOND),
        ("yaml\n--- a: 1", (2, 5), AFTER_START),
        ("yaml\n---\na: 1\n---\nb: 2", (4, 1), SECOND),
        ("yaml\n---\n---\na: 1", (3, 1), SECOND),
        ("yaml\na: 1\n---", (3, 1), SECOND),
        ("yaml\na: 1\n...\nb: 2", (4, 1), SECOND),
        ("yaml\na: 1\n... b: 2", (3, 5), AFTER_END),
        ("yaml\n... a: 1", (2, 5), AFTER_END),
        ("yaml\n- 1\n...\n- 2", (4, 1), SECOND),
        ("yaml\n[1]\n...\n[2]", (4, 1), SECOND),
        ("yaml\n...\na: 1", (3, 1), SECOND),
        ("yaml\n? a\n: b", (2, 1), COMPLEX),
        ("yaml\n?\n  a\n: b", (2, 1), COMPLEX),
        ("yaml\n?\n  a", (2, 1), COMPLEX),
        ("yaml\n- ?\n  a", (2, 3), COMPLEX),
        ("yaml\n- ?\n  a\n  : b", (2, 3), COMPLEX),
        ("yaml\na: 1\n? b\n: 2", (3, 1), COMPLEX),
        ("yaml\na: 1\n?\n  b\n: 2", (3, 1), COMPLEX),
        ("yaml\nk: ? a", (2, 4), COMPLEX),
        ("yaml\nk: ?", (2, 4), COMPLEX),
        ("yaml\n{ ? a: 1 }", (2, 3), COMPLEX),
        ("yaml\n{ ? : 1 }", (2, 3), COMPLEX),
        ("yaml\n[? a]", (2, 2), COMPLEX),
        ("yaml\n[?]", (2, 2), COMPLEX),
        ("yaml\na:\n  ?", (3, 3), COMPLEX),
        // The first one counts.
        ("yaml\na: [1\nb: *missing", (2, 4), open),
        (
            "yaml\na: *first\nb: *second",
            (2, 4),
            "no value before this alias has the anchor `&first`",
        ),
        ("yaml\na: 1\n? b\n---\nc: 3", (3, 1), COMPLEX),
        ("yaml\na: 1\na: 2\nb: [1\n", (4, 4), open),
        (
            "yaml\na: 1\n  b\nc: *no",
            (4, 4),
            "no value before this alias has the anchor `&no`",
        ),
        // What the reference has no case for.
        ("yaml\na: {b: 1\nc: 2", (2, 4), brace),
        (
            "yaml\na: {b: [1, 2}",
            (2, 13),
            "missed comma between flow collection entries",
        ),
        ("yaml\na: \"b\nc: 2", (2, 4), "this `\"` is never closed"),
        ("yaml\na: 'b\nc: 2", (2, 4), "this `'` is never closed"),
        ("yaml\na: [\"b\nc: \"2", (2, 4), open),
        ("yaml\na: \"b\\q\"", (2, 7), "unknown escape sequence"),
        (
            "yaml\na: @b",
            (2, 4),
            "a value cannot start with `@`: put it in quotes",
        ),
        (
            "yaml\na: `b`",
            (2, 4),
            "a value cannot start with \"`\": put it in quotes",
        ),
        (
            "yaml\n# x\n%% b",
            (3, 1),
            "a value cannot start with `%`: put it in quotes",
        ),
        (
            "yaml\na: ]",
            (2, 4),
            "a value cannot start with `]`: put it in quotes",
        ),
        (
            "yaml\n[a, | ]",
            (2, 5),
            "a value cannot start with `|`: put it in quotes",
        ),
        ("yaml\na: - b", (2, 4), "a list item cannot start here"),
        ("yaml\n\t- b", (2, 1), TAB),
        ("yaml\na:\n\tb: 1", (3, 1), TAB),
        ("yaml\na: \"b\" c", (2, 8), INDENTATION),
        ("yaml\n\"b\" c", (2, 5), "unexpected text after the value"),
        (
            "yaml\na: *",
            (2, 5),
            "name of an alias node must contain at least one character",
        ),
        ("yaml\na: \u{1F600} b: 1", (2, 7), INDENTATION),
    ]);
}

#[test]
fn a_broken_statement_is_an_error_at_its_place() {
    for (text, place, message) in [
        (
            "yaml\ndirection TR\na: 1",
            (2, 11),
            "Expected `TB`, `TD`, `BT`, `LR` or `RL` after `direction`, got `TR`.",
        ),
        ("yaml\ndirection\na: 1", (2, 10), "got a line break."),
        (
            "yaml\ndirection TB a: 1\nb: 2",
            (2, 14),
            "Expected the end of the line after the statement, got `a`.",
        ),
        (
            "---\ntitle: T\n---\nyaml\nclassDef hot fill:#f00\ndirection TR\na: 1",
            (6, 11),
            "got `TR`.",
        ),
        ("yaml\ndirection {\na: 1", (2, 11), "got `{`."),
        (
            "yaml\ndirection [1, 2\ndirection TB\na: 1",
            (2, 11),
            "got `[`.",
        ),
        ("yaml\nclassDef hot\na: 1", (2, 13), "Expected the styles"),
        (
            "yaml\nclass fruits\na: 1",
            (2, 13),
            "Expected a class name, got a line break.",
        ),
        (
            "yaml\nstyle fruits,empty fill:#f00\nfruits: 1",
            (2, 13),
            "`style` names one path",
        ),
        (
            "yaml\nclass fruits[x] hot\nfruits:\n  - 1",
            (2, 13),
            "This is not a path.",
        ),
        (
            "yaml\nclass [\"a hot\na: 1",
            (2, 8),
            "This string has no closing",
        ),
        (
            "yaml\nclass fruits hot cold\nfruits: 1",
            (2, 18),
            "Expected the end of the line",
        ),
        (
            "yaml\naccDescr { ok } extra\na: 1",
            (2, 17),
            "Expected the end of the line",
        ),
        (
            "yaml\naccDescr {\n  never closed",
            (2, 1),
            "The `accDescr {` has no closing `}`.",
        ),
        (
            "yaml\nfruits@{ view: open }\nfruits:\n  - 1",
            (2, 7),
            "`@{ … }` takes only",
        ),
        (
            "yaml\nfruits@{ view: collapsed, x: 1 }\nfruits:\n  - 1",
            (2, 7),
            "`@{ … }` takes only",
        ),
        (
            "yaml\nfruits@{ view: collapsed\nfruits:\n  - 1",
            (2, 7),
            "`@{ … }` takes only",
        ),
        (
            "yaml\nfruits@{ }\nfruits:\n  - 1",
            (2, 7),
            "`@{ … }` takes only",
        ),
        (
            "yaml\nfruits@{ view: collapsed } extra\nfruits:\n  - 1",
            (2, 28),
            "Expected the end of the line",
        ),
        (
            "yaml a: 1",
            (1, 6),
            "The header stands alone on its line: start the YAML document on the next line, not with `a` here.",
        ),
    ] {
        let found = error(text);
        assert_eq!((found.line, found.column), place, "{text}\n{found}");
        assert!(found.message.contains(message), "{text}\n{found}");
    }
    check_errors(&[
        ("yaml\ndirection TB\n  a: 1\nb: 2", (4, 1), INDENTATION),
        (
            "yaml\ndirection TB\n  ---\n  a: 1\nb: 2",
            (5, 1),
            INDENTATION,
        ),
        ("yaml\n---\n  hello\n world", (4, 2), INDENTATION),
        ("yaml\n---\n  [1,\n 2]", (4, 2), INDENTATION),
        ("yaml\ndirection TB\n\ta: 1", (3, 1), TAB),
        ("yaml\n---\n  a: 1\n---\nb: 2", (4, 1), SECOND),
        (
            "yaml\nclass missing hot\na: [1",
            (3, 4),
            "this `[` is never closed with `]`",
        ),
    ]);
}

#[test]
fn statements_stand_before_the_document() {
    let text = "yaml\naccTitle: A\naccTitle:   B   two  %% note\naccDescr: First\naccDescr {\n  x\n\n   y\n}\ndirection TB\n%% a comment\ndirection RL %% the last one counts\nclassDef hot fill:#fff5ad,stroke:#ca8a04\nclassDef a,b-2 fill:#fff\nclassDef a stroke:#000\nclass fruits[0],[\"first name\"],$ hot\nclass fruits[0] a\nstyle $.fruits[1] stroke-width:3px %% comment\nfruits@{ view: collapsed }\nfruits@{ view: expanded }\n[\"fruits\"][1]@{view: collapsed}\nfruits:\n  - name: Apple\n  - name: Banana\nfirst name: Ann\n";
    let (diagram, warnings) = read(text);
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(
        (
            diagram.acc_title.as_str(),
            diagram.acc_descr.as_str(),
            diagram.direction.as_str()
        ),
        ("B two", "x\ny", "RL")
    );
    let classes: Vec<String> = diagram
        .classes
        .iter()
        .map(|class| format!("{} {}", class.ids.join(","), class.styles.join(",")))
        .collect();
    assert_eq!(
        classes,
        [
            "hot fill:#fff5ad,stroke:#ca8a04",
            "a,b-2 fill:#fff",
            "a stroke:#000"
        ]
    );
    assert_eq!(
        shown(&diagram.root),
        r#"{fruits: [{name: "Apple"} .hot .a, {name: "Banana"} stroke-width:3px -] +, first name: "Ann" .hot} .hot"#
    );
}

#[test]
fn what_looks_like_a_statement_in_the_document_is_an_entry() {
    for (text, expected) in [
        ("direction: RL\na: 1", r#"{direction: "RL", a: 1}"#),
        (
            "class : x\nclassDef: hot\nstyle: bold\ndirection: TB",
            r#"{class: "x", classDef: "hot", style: "bold", direction: "TB"}"#,
        ),
        (
            "a: 1\nclass: x\naccTitle: T\naccDescr: D",
            r#"{a: 1, class: "x", accTitle: "T", accDescr: "D"}"#,
        ),
        (
            "---\naccTitle: T\naccDescr: D",
            r#"{accTitle: "T", accDescr: "D"}"#,
        ),
        ("---\nclass fruits hot", r#""class fruits hot""#),
        ("class.x: 1", "{class.x: 1}"),
        ("accTitles: 1", "{accTitles: 1}"),
        ("[1, 2]", "[1, 2]"),
        ("{a: 1}", "{a: 1}"),
        (
            "---\n\"100%%\": \"%% literal\"\n# comment",
            r#"{100%%: "%% literal"}"#,
        ),
        ("# comment\na: 100%% sure", r#"{a: "100%% sure"}"#),
    ] {
        assert_eq!(document(text), expected, "{text}");
    }
    let (diagram, _) =
        read("    yaml\n    direction TB\n    ---\n    services:\n      web: nginx\n");
    assert_eq!(diagram.direction, "TB");
    assert_eq!(shown(&diagram.root), r#"{services: {web: "nginx"}}"#);
}

#[test]
fn a_path_to_nothing_is_a_warning() {
    let (_, warnings) = read(
        "yaml\nclass fruits,nope,fruits[2],fruits[0].name.x hot\nempty@{ view: collapsed }\n$@{ view: collapsed }\nalias@{ view: collapsed }\nclass alias.name hot\nfruits:\n  - &a\n    name: Apple\nempty: {}\nalias: *a\n",
    );
    let paths: Vec<&str> = warnings
        .iter()
        .map(|warning| warning.split('`').nth(1).unwrap_or(warning))
        .collect();
    assert_eq!(
        paths,
        [
            "nope",
            "fruits[2]",
            "fruits[0].name.x",
            "empty",
            "the document cannot be folded: it has no row to show the fold",
            "alias",
            "alias.name"
        ]
    );
}

#[test]
fn a_directive_in_the_document_sets_nothing() {
    let theme = |text: &str| {
        let (prepared, diagram) = prepare_and_detect(text).expect("the front matter is valid");
        let config =
            config::read_prepared(&prepared, Some(diagram)).expect("the directives are valid");
        config
            .get("theme")
            .and_then(|theme| theme.as_str().map(str::to_owned))
    };
    let dark = "%%{init: {\"theme\": \"dark\"}}%%";
    for (text, expected) in [
        (format!("{dark}\nyaml\na: 1"), Some("dark")),
        (format!("yaml\n{dark}\na: 1"), Some("dark")),
        (format!("yaml\n{dark}a: 1"), Some("dark")),
        (format!("yaml\na: 1\nb: '{dark}'"), None),
        (format!("yaml\n# {dark}\na: 1"), None),
        (
            "yaml\nclass [\"%%{init: {'theme': 'dark'}}%%\"] hot\na: 1".to_owned(),
            None,
        ),
        // A text with an error in a statement is read as a whole.
        (format!("yaml\ndirection XX\nb: '{dark}'"), Some("dark")),
    ] {
        assert_eq!(theme(&text).as_deref(), expected, "{text}");
    }
}

#[test]
fn a_document_that_looks_like_markup_stays_as_written() {
    assert_eq!(
        document("a: <b class=\"x\">&amp;</b>\nb: \"<i id='y'>#35;</i>\""),
        r#"{a: "<b class=\"x\">&amp;</b>", b: "<i id='y'>#35;</i>"}"#
    );
}

#[test]
fn a_document_nests_as_deep_as_the_reader_goes() {
    let nested = |depth: usize| {
        let mut text = String::from("yaml\n");
        for level in 0..depth {
            let _ = writeln!(text, "{}a:", " ".repeat(level));
        }
        text
    };
    assert!(yaml::parse(&nested(99)).is_ok());
    assert!(error(&nested(100)).message.contains("nesting exceeded"));
}

#[test]
fn aliases_cannot_make_a_document_of_any_size() {
    let long = "x".repeat(4000);
    let mut text = format!("yaml\na: &a {long}\nb:\n");
    text.push_str(&"- *a\n".repeat(2000));
    let found = error(&text);
    assert!(found.message.contains("size limit"), "{found}");
    assert_eq!(found.column, 3);

    let mut text = format!("yaml\n&a {long}: 1\n");
    text.push_str(&"*a : 1\n".repeat(2000));
    assert!(error(&text).message.contains("size limit"));
}

#[test]
fn many_entries_anchors_and_aliases_take_linear_time() {
    let started = std::time::Instant::now();
    let mut text = String::from("yaml\n");
    for index in 0..40_000 {
        let _ = writeln!(
            text,
            "- &a{index} k{index}: &b{index} {{x: *a{index}}}\n  l: *b{index}"
        );
    }
    assert!(yaml::parse(&text).is_ok());
    let mut text = String::from("yaml\n&first a: 1\n");
    for index in 0..40_000 {
        let _ = writeln!(text, "k{index}: &a{index} {index}");
    }
    assert!(yaml::parse(&text).is_ok());
    let elapsed = started.elapsed();
    assert!(elapsed.as_secs() < 20, "{elapsed:?}");
}
