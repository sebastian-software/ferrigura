//! The JSON diagram: the specs of Mermaid 13's parser (`packages/diagram-json/src/parser/
//! {parse,classes,fold}.spec.ts`), and what ferrigura adds to them. The rules are in
//! `docs/diagrams/json.md`.

use ferrigura_model::json::{JsonContent, JsonDiagram, JsonValue, JsonView};
use ferrigura_syntax::preprocess::prepare;
use ferrigura_syntax::{DiagramType, ParseError, config, detect, json, prepare_and_detect};

fn read(text: &str) -> (JsonDiagram, Vec<String>) {
    let prepared = prepare(text).expect("the front matter is valid");
    json::parse_prepared_with_warnings(&prepared).unwrap_or_else(|error| panic!("{text}\n{error}"))
}

fn error(text: &str) -> ParseError {
    match json::parse(text) {
        Err(error) => error,
        Ok(diagram) => panic!("{text}\nparses as {diagram:?}"),
    }
}

/// Every value that a statement names, with its path as the statements write it.
fn named(root: &JsonValue) -> Vec<(String, String)> {
    fn walk(value: &JsonValue, path: &str, out: &mut Vec<(String, String)>) {
        let mut given: Vec<String> = value
            .classes
            .iter()
            .map(|name| format!(".{name}"))
            .collect();
        given.extend(value.styles.iter().cloned());
        given.extend(value.view.map(|view| format!("{view:?}")));
        if !given.is_empty() {
            out.push((path.to_owned(), given.join(" ")));
        }
        match &value.content {
            JsonContent::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    walk(item, &format!("{path}[{index}]"), out);
                }
            }
            JsonContent::Object(members) => {
                for member in members {
                    walk(&member.value, &format!("{path}.{}", member.key), out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(root, "$", &mut out);
    out
}

fn pairs(named: &[(String, String)]) -> Vec<(&str, &str)> {
    named
        .iter()
        .map(|(path, given)| (path.as_str(), given.as_str()))
        .collect()
}

#[test]
fn the_first_problem_of_the_document_is_an_error_at_its_place() {
    for (name, text, (line, column), message) in [
        (
            "a trailing comma",
            "json\n{\n  \"a\": 1,\n}",
            (4, 1),
            "Expected a key in double quotes, got `}`. JSON allows no comma after the last entry.",
        ),
        (
            "a trailing comma in an array",
            "json\n[1,\n]",
            (3, 1),
            "got `]`. JSON allows no comma after the last entry.",
        ),
        ("two commas", "json\n[1,,2]", (2, 4), "Expected a value"),
        (
            "an unquoted key",
            "json\n{ a: 1 }",
            (2, 3),
            "Expected a key in double quotes or `}`, got `a`.",
        ),
        (
            "a single-quoted string",
            "json\n{ \"a\": 'x' }",
            (2, 8),
            "Expected a value",
        ),
        (
            "a comment",
            "json\n{\n  // no\n  \"a\": 1 }",
            (3, 3),
            "Expected a key in double quotes or `}`, got `/`.",
        ),
        (
            "a %% comment in the value",
            "json\n{\n  %% no\n  \"a\": 1 }",
            (3, 3),
            "Expected a key",
        ),
        (
            "a missing colon",
            "json\n{ \"a\" 1 }",
            (2, 7),
            "Expected `:` after the key, got a number.",
        ),
        (
            "a missing comma",
            "json\n[1 2]",
            (2, 4),
            "Expected `,` or `]`, got a number.",
        ),
        (
            "an unclosed object",
            "json\n{ \"a\": 1",
            (2, 9),
            "Expected `,` or `}`, got the end of the text.",
        ),
        (
            "an unclosed string",
            "json\n{ \"a\": \"x\n}",
            (2, 8),
            "This string has no closing `\"`.",
        ),
        (
            "an unclosed key",
            "json\n{ \"a: 1\n}",
            (2, 3),
            "This string has no closing `\"`.",
        ),
        (
            "a bad escape",
            "json\n[\"a\\qb\"]",
            (2, 4),
            "Unknown escape",
        ),
        (
            "a bad unicode escape",
            "json\n[\"\\u12g4\"]",
            (2, 3),
            "Unknown escape",
        ),
        (
            "half a unicode escape",
            "json\n[\"\\u12",
            (2, 3),
            "Unknown escape",
        ),
        (
            "an escape without a letter",
            "json\n[\"\\",
            (2, 3),
            "Unknown escape",
        ),
        (
            "an escape before another alphabet",
            "json\n[\"\\uäöüß\"]",
            (2, 3),
            "Unknown escape",
        ),
        (
            "a raw tab in a string",
            "json\n[\"a\tb\"]",
            (2, 4),
            "control character",
        ),
        (
            "a leading zero",
            "json\n[012]",
            (2, 2),
            "This is not a JSON number",
        ),
        (
            "a bare point",
            "json\n[1.]",
            (2, 2),
            "This is not a JSON number",
        ),
        (
            "no whole part",
            "json\n[-.5]",
            (2, 2),
            "This is not a JSON number",
        ),
        (
            "an empty exponent",
            "json\n[1e+]",
            (2, 2),
            "This is not a JSON number",
        ),
        (
            "a sign alone",
            "json\n[-]",
            (2, 2),
            "This is not a JSON number",
        ),
        ("NaN", "json\n[NaN]", (2, 2), "got `NaN`."),
        (
            "two values",
            "json\n{}\n{}",
            (3, 1),
            "Unexpected `{` after the JSON value: a JSON diagram holds one value after its header.",
        ),
        (
            "text after the value",
            "json\n{} x",
            (2, 4),
            "Unexpected `x` after the JSON value",
        ),
        (
            "a no-break space between tokens",
            "json\n[1,\u{a0}2]",
            (2, 4),
            "got the character U+00A0.",
        ),
        (
            "the header in the value",
            "json\n[json]",
            (2, 2),
            "got `json`.",
        ),
        (
            "a directive in the value",
            "json\n[\n%%{init: {}}%%\n1]",
            (3, 1),
            "Expected a value",
        ),
        (
            "text on the header line",
            "json {\"a\": 1}",
            (1, 6),
            "The header stands alone on its line: start the JSON document on the next line, not with `{` here.",
        ),
        (
            "an unknown direction",
            "json\ndirection TR\n{}",
            (2, 11),
            "Expected `TB`, `TD`, `BT`, `LR` or `RL` after `direction`, got `TR`.",
        ),
        (
            "a direction without a value",
            "json\ndirection\n{}",
            (2, 10),
            "got a line break.",
        ),
        (
            "text after a statement",
            "json\ndirection TB {}",
            (2, 14),
            "Expected the end of the line after the statement, got `{`.",
        ),
        (
            "a statement on the line of the value",
            "json\n{} direction TB",
            (2, 4),
            "Unexpected `direction` after the JSON value",
        ),
        (
            "a direction in the value",
            "json\n[direction]",
            (2, 2),
            "got `direction`.",
        ),
        (
            "a long word",
            "json\nthis_word_has_more_than_twenty_four_letters",
            (2, 1),
            "got `this_word_has_more_than_…`.",
        ),
        (
            "front matter counts",
            "---\ntitle: T\n---\njson\n{ \"a\": }",
            (5, 8),
            "Expected a value",
        ),
        (
            "comments and directives count",
            "%% a\n%%{init: {\n}}%%\njson\n%% b\n[é, }]",
            (6, 2),
            "got `é`.",
        ),
        (
            "no header",
            "jsonx\n{}",
            (1, 1),
            "Expected `json` or `json-beta`, got `jsonx`.",
        ),
        (
            "a statement that is none",
            "json\naccTitle Order\n{}",
            (2, 1),
            "Expected a value",
        ),
    ] {
        let found = error(text);
        assert_eq!(
            (found.line, found.column),
            (line, column),
            "{name}: {found}"
        );
        assert!(found.message.contains(message), "{name}: {found}");
    }
    // A `\r\n` is one line break.
    assert_eq!(error("json\r\n[1,\r\n]").line, 3);
}

#[test]
fn a_document_nests_256_levels() {
    let nested = |levels: usize| format!("json\n{}1{}", "[".repeat(levels), "]".repeat(levels));
    assert!(json::parse(&nested(256)).is_ok());
    let objects = format!("json\n{}", "{\"a\":".repeat(300));
    for (text, column) in [(nested(100_000), 257), (objects, 1281)] {
        let found = error(&text);
        assert_eq!((found.line, found.column), (2, column));
        assert_eq!(found.message, "The value is nested deeper than 256 levels.");
    }
}

#[test]
fn every_kind_of_value_is_a_document() {
    let content = |body: &str| read(&format!("json\n{body}")).0.root.content;
    assert_eq!(content("{}"), JsonContent::Object(Vec::new()));
    assert_eq!(content("[ ]"), JsonContent::Array(Vec::new()));
    assert_eq!(content("true"), JsonContent::Boolean(true));
    assert_eq!(content("false"), JsonContent::Boolean(false));
    assert_eq!(content("null"), JsonContent::Null);
    for number in ["0", "-0", "-1.5e-10", "1E+2", "1.50", "10"] {
        assert_eq!(content(number), JsonContent::Number(number.to_owned()));
    }
    for (body, text) in [
        ("\"s\"", "s"),
        ("\"\"", ""),
        (
            r#""\"\\\/\b\f\n\r\t\u00e9\ud83d\ude00""#,
            "\"\\/\u{8}\u{c}\n\r\té😀",
        ),
        // A surrogate alone, two in the wrong order, and one before another character.
        (r#""\ud83d""#, "\u{fffd}"),
        (r#""\ude00\ud83d""#, "\u{fffd}\u{fffd}"),
        (r#""\ud83dx\ud83d\u0041""#, "\u{fffd}x\u{fffd}A"),
        // Nothing in a string is a comment, an entity, a directive or an HTML attribute.
        (
            r#""100%% sure #35; %%{init: {}}%% <b class=\"x\">""#,
            "100%% sure #35; %%{init: {}}%% <b class=\"x\">",
        ),
    ] {
        assert_eq!(
            content(body),
            JsonContent::String(text.to_owned()),
            "{body}"
        );
    }
    let spread = content(" \t{ \"a\" :\r\n 1 ,\n\n \"b\" : [ ] }  \n\n");
    assert_eq!(spread, content(r#"{"a":1,"b":[]}"#));
}

#[test]
fn a_document_that_looks_like_markup_stays_as_written() {
    // The rule for HTML attributes in labels would turn the quotes of `"c="` into apostrophes.
    let (diagram, _) = read("json\n{\"a<b\": 1, \"c=\" : 2, \"d>\": 3}");
    let JsonContent::Object(members) = diagram.root.content else {
        panic!("the document is an object");
    };
    let keys: Vec<&str> = members.iter().map(|member| member.key.as_str()).collect();
    assert_eq!(keys, ["a<b", "c=", "d>"]);
}

#[test]
fn a_header_alone_is_an_error() {
    for text in [
        "json",
        "json-beta\n",
        "\n\n  json  \n\n",
        "json\naccTitle: A\n",
    ] {
        let found = error(text);
        assert_eq!(
            found.message,
            "Expected a JSON value, got the end of the text."
        );
    }
    let found = error("---\ntitle: [\n---\njson\n{}");
    assert!(found.message.contains("front matter"), "{found}");
}

#[test]
fn the_header_is_a_word_of_its_own() {
    for text in [
        "json\n{}",
        "json-beta\n{}",
        "%% a\n  json %% b\n{}",
        "---\ntitle: T\n---\njson\n{}",
        "%% a\n---\ntitle: T\n---\njson\n{}",
        "json{}",
    ] {
        assert_eq!(detect(text), Some(DiagramType::Json), "{text}");
    }
    for text in ["jsonp\n{}", "json-b\n{}", "json5\n{}", "{}"] {
        assert_eq!(detect(text), None, "{text}");
    }
    assert_eq!(read("---\ntitle: T\n---\njson\n{}").0.title, "T");
    assert_eq!(
        read("%% a\n%%{wrap}%%\n---\ntitle: T\n---\njson\n{}")
            .0
            .title,
        "T"
    );
    // Detection drops a second block too.
    let twice = "---\ntitle: T\n---\n%% a\n---\ntitle: U\n---\njson\n{}";
    assert_eq!(detect(twice), Some(DiagramType::Json));
    assert_eq!(read(twice).0.title, "T");
}

#[test]
fn statements_stand_before_and_after_the_value() {
    let (diagram, warnings) = read(
        "json %% the header\n\naccTitle: A\ndirection TB %% down\n%%{init: {}}%% { \"a\": 1 } %% the value\n\naccTitle:   B   two  %% note\naccDescr {\n  x\n\n   y\n} %%{wrap}%%\ndirection BT\n",
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(diagram.direction, "BT");
    assert_eq!(diagram.acc_title, "B two");
    assert_eq!(diagram.acc_descr, "x\ny");
    assert_eq!(read("json\n{}").0.direction, "LR");
    assert_eq!(read("json\n{}\ndirection TD").0.direction, "TB");
    assert_eq!(read("json\ndirection RL\n{}").0.direction, "RL");
    assert_eq!(read("json\ndirection LR\n{}").0.direction, "LR");
    assert_eq!(read("json\naccDescr: one line\n{}").0.acc_descr, "one line");
    let found = error("json\n{}\naccDescr {\n  x");
    assert_eq!((found.line, found.column), (3, 1));
    assert_eq!(found.message, "The `accDescr {` has no closing `}`.");
}

const BODY: &str = r#"{
  "fruits": [ { "name": "Apple" }, { "name": "Banana", "tags": ["x", "y"] } ],
  "first name": "Ann",
  "a\"b": { "c": 1 },
  "dup": { "a": 1 },
  "dup": { "b": 2 },
  "$": 3,
  "empty": {}
}"#;

/// The warnings, but the one about the key that the body repeats.
fn warnings(all: Vec<String>) -> Vec<String> {
    let (repeated, rest): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|warning| warning.contains("used more than once"));
    assert_eq!(
        repeated,
        [
            "the key \"dup\" is used more than once in an object: every row is drawn, and a path names the first one"
        ]
    );
    rest
}

#[test]
fn a_path_names_a_value() {
    for (path, value) in [
        ("$", "$"),
        ("fruits", "$.fruits"),
        ("$.fruits", "$.fruits"),
        ("$[\"fruits\"][1]", "$.fruits[1]"),
        ("fruits[1].tags[0]", "$.fruits[1].tags[0]"),
        ("[\"fruits\"][0].name", "$.fruits[0].name"),
        ("[\"first name\"]", "$.first name"),
        ("[\"first\\u0020name\"]", "$.first name"),
        ("[\"a\\\"b\"].c", "$.a\"b.c"),
        // A key `$` is quoted, or its path would be the document's.
        ("[\"$\"]", "$.$"),
        ("$.$", "$.$"),
        ("empty", "$.empty"),
    ] {
        let (diagram, all) = read(&format!("json\nclass {path} hot\n{BODY}\n"));
        assert_eq!(warnings(all), Vec::<String>::new(), "{path}");
        assert_eq!(pairs(&named(&diagram.root)), [(value, ".hot")], "{path}");
    }
    // A path goes through the first one of a repeated key.
    let (diagram, all) = read(&format!(
        "json\nstyle dup.a fill:#f00\nstyle dup.b fill:#0f0\n{BODY}"
    ));
    assert_eq!(
        warnings(all),
        ["no value has the path `dup.b`: the statement has no effect on it"]
    );
    assert_eq!(pairs(&named(&diagram.root)), [("$.dup.a", "fill:#f00")]);
    // The one on the outside of the array, too.
    let (diagram, _) = read("json\n[[1, 2], 3]\nstyle $[0][1] fill:#f00\nstyle [1] fill:#0f0");
    assert_eq!(
        pairs(&named(&diagram.root)),
        [("$[0][1]", "fill:#f00"), ("$[1]", "fill:#0f0")]
    );
}

#[test]
fn a_path_to_nothing_is_a_warning() {
    for path in [
        "nope",
        "fruits[2]",
        "fruits[0].name.x",
        "[\"nope\"]",
        "$[0]",
        "fruits[99999999999999999999999]",
    ] {
        let (diagram, all) = read(&format!("json\nclass fruits,{path} hot\n{BODY}\n"));
        assert_eq!(
            warnings(all),
            [format!(
                "no value has the path `{path}`: the statement has no effect on it"
            )]
        );
        assert_eq!(
            pairs(&named(&diagram.root)),
            [("$.fruits", ".hot")],
            "{path}"
        );
    }
}

#[test]
fn classes_and_styles_add_up() {
    let (diagram, all) = read(&format!(
        "json\nclassDef a,b-2 fill:#fff , stroke:rgb(1, 2, 3)%%x\nclassDef a color:#000,\nclass fruits[0],[\"first name\"] a %% two\n{BODY}\nclass fruits[0] b-2\nstyle fruits[0] stroke-width:3px, fill:#eee\nstyle fruits[0] stroke:#000"
    ));
    assert_eq!(warnings(all), Vec::<String>::new());
    let classes: Vec<(String, String)> = diagram
        .classes
        .iter()
        .map(|class| (class.ids.join(" "), class.styles.join(" | ")))
        .collect();
    assert_eq!(
        pairs(&classes),
        [
            ("a b-2", "fill:#fff | stroke:rgb(1, 2, 3)"),
            ("a", "color:#000"),
        ]
    );
    assert_eq!(
        pairs(&named(&diagram.root)),
        [
            (
                "$.fruits[0]",
                ".a .b-2 stroke-width:3px fill:#eee stroke:#000"
            ),
            ("$.first name", ".a"),
        ]
    );
}

/// A string on a long line and a class with many names take the time and the room of their text: a
/// parser that reads the rest of the line for each string, or copies the styles for each name, does
/// not finish this in minutes.
#[test]
fn a_long_line_and_a_large_class_are_read_in_linear_time() {
    let (diagram, _) = read(&format!("json\n[{}\"x\"]", "\"x\",".repeat(400_000)));
    assert_eq!(diagram.root.content.entry_count(), Some(400_001));

    let names = (0..20_000).map(|name| format!("c{name}"));
    let names = names.collect::<Vec<_>>().join(",");
    let styles = ["color:red"; 20_000].join(",");
    let (diagram, _) = read(&format!("json\nclassDef {names} {styles}\n0"));
    let [class] = diagram.classes.as_slice() else {
        panic!("one statement");
    };
    assert_eq!((class.ids.len(), class.styles.len()), (20_000, 20_000));

    let color = format!("rgb({}1)", "1,".repeat(100_000));
    let (diagram, _) = read(&format!("json\nstyle $ fill:{color}\n0"));
    let [style] = diagram.root.styles.as_slice() else {
        panic!("one declaration");
    };
    assert_eq!(*style, format!("fill:{}", color.replace(',', ", ")));
}

#[test]
fn the_name_of_a_class_has_at_most_200_characters() {
    let name = "n".repeat(200);
    let (diagram, _) = read(&format!("json\nclass $ {name}\n0"));
    assert_eq!(diagram.root.classes, std::slice::from_ref(&name));
    for statement in ["class $ ", "classDef "] {
        let found = error(&format!("json\n{statement}{name}n color:red\n0"));
        assert_eq!(
            (found.line, found.column, found.message.as_str()),
            (
                2,
                statement.len() + 1,
                "A class name is at most 200 characters long."
            )
        );
    }
}

#[test]
fn what_looks_like_a_directive_in_the_document_or_in_a_path_sets_nothing() {
    let key = "%%{init: {'theme': 'dark'}}%%";
    let theme = |text: &str| {
        let config = config::read(text).expect("the configuration is valid");
        config
            .get("theme")
            .and_then(|theme| theme.as_str().map(str::to_owned))
    };
    let document = format!("{{\"{key}\": {{\"b\": 1}}}}");
    for statement in [
        format!("style [\"{key}\"] color:red"),
        format!("class $,[\"{key}\"].b hot"),
        format!("[\"{key}\"]@{{ view: collapsed }}"),
    ] {
        assert_eq!(theme(&format!("json\n{statement}\n{document}")), None);
        assert_eq!(theme(&format!("json\n{document}\n{statement}")), None);
    }
    assert_eq!(
        theme(&format!("json\n{document}\n{key}")).as_deref(),
        Some("dark")
    );
}

#[test]
fn a_broken_statement_is_an_error_at_its_place() {
    for (statement, column, message) in [
        (
            "classDef hot",
            13,
            "Expected the styles, such as `fill:#f96,stroke:#333`, got a line break.",
        ),
        ("classDef", 9, "Expected a class name, got a line break."),
        (
            "classDef 1a fill:#f00",
            10,
            "Expected a class name, got a number.",
        ),
        ("classDef a, fill:#f00", 12, "Expected a class name"),
        (
            "classDef a.b fill:#f00",
            11,
            "A class name is letters, digits, `_` and `-`",
        ),
        (
            "class fruits",
            13,
            "Expected a class name, got a line break.",
        ),
        ("class", 6, "Expected a path, got a line break."),
        (
            "class fruits hot cold",
            18,
            "Expected the end of the line after the statement, got `cold`.",
        ),
        ("class fruits hot!", 17, "A class name is"),
        ("class fruits[x] hot", 13, "This is not a path."),
        ("class fruits,1 hot", 14, "This is not a path."),
        (
            "class fruits \"hot\"",
            14,
            "Expected a class name, got a string.",
        ),
        ("class fruits[01] hot", 13, "This is not a path."),
        ("class fruits[1 hot", 13, "This is not a path."),
        ("class fruits[\"a\" hot", 13, "This is not a path."),
        ("class fruits. hot", 13, "This is not a path."),
        ("class a-b hot", 8, "This is not a path."),
        ("class 1 hot", 7, "This is not a path."),
        ("class [\"a hot", 8, "This string has no closing `\"`."),
        ("class [\"\\q\"] hot", 9, "Unknown escape"),
        (
            "style fruits,empty fill:#f00",
            13,
            "`style` names one path: use `class` and a `classDef` for several.",
        ),
        ("style fruits", 13, "Expected the styles"),
        ("style fruits!", 13, "This is not a path."),
        ("style 1 fill:#f00", 7, "This is not a path."),
        ("fruits..a@{ view: collapsed }", 7, "This is not a path."),
        ("fruits\"a\"@{ view: collapsed }", 7, "This is not a path."),
        ("fruits[\"a", 1, "Expected a value"),
        (
            "fruits@{ view: open }",
            7,
            "`@{ … }` takes only `view: collapsed` or `view: expanded`",
        ),
        ("fruits@{ view: collapsed, x: 1 }", 7, "`@{ … }` takes only"),
        ("fruits@{ view: [ }", 7, "`@{ … }` takes only"),
        ("fruits@{ view: 1 }", 7, "`@{ … }` takes only"),
        ("fruits@{ view: collapsed", 7, "`@{ … }` takes only"),
        ("fruits@{ }", 7, "`@{ … }` takes only"),
        (
            "fruits@{ view: collapsed } x",
            28,
            "Expected the end of the line after the statement",
        ),
    ] {
        let found = error(&format!("json\n{statement}\n{BODY}\n"));
        assert_eq!(
            (found.line, found.column),
            (2, column),
            "{statement}: {found}"
        );
        assert!(found.message.contains(message), "{statement}: {found}");
    }
}

#[test]
fn a_statement_folds_or_opens_an_object_or_an_array() {
    let views = |statements: &str| {
        let (diagram, all) = read(&format!("json\n{statements}\n{BODY}\n"));
        let named = named(&diagram.root);
        (named, warnings(all))
    };
    let collapsed = |path: &str| vec![(path.to_owned(), "Collapsed".to_owned())];
    for (statement, path) in [
        ("fruits[1].tags@{ view: collapsed }", "$.fruits[1].tags"),
        ("fruits@{view: collapsed} %% a comment", "$.fruits"),
        ("[\"fruits\"][0]@{ view: \"collapsed\" }", "$.fruits[0]"),
        ("[\"a\\\"b\"]@{ view: collapsed }", "$.a\"b"),
        ("dup@{ view: collapsed }", "$.dup"),
    ] {
        assert_eq!(
            views(statement),
            (collapsed(path), Vec::new()),
            "{statement}"
        );
    }
    // The last statement for a value counts.
    let (named, _) =
        views("fruits@{ view: collapsed }\nfruits@{ view: expanded }\n$@{ view: expanded }");
    assert_eq!(pairs(&named), [("$", "Expanded"), ("$.fruits", "Expanded")]);
    for (statement, warning) in [
        (
            "empty@{ view: collapsed }",
            "the value at `empty` is empty: there is nothing to fold or to open",
        ),
        (
            "[\"first name\"]@{ view: collapsed }",
            "no object or array has the path `[\"first name\"]`: there is nothing to fold or to open",
        ),
        (
            "missing@{ view: expanded }",
            "no object or array has the path `missing`: there is nothing to fold or to open",
        ),
        (
            "$@{ view: collapsed }",
            "the document cannot be folded: it has no row to show the fold",
        ),
    ] {
        assert_eq!(
            views(statement),
            (Vec::new(), vec![warning.to_owned()]),
            "{statement}"
        );
    }
    // A bracket that no `@{` follows opens the value.
    assert!(matches!(
        read("json\n[\"a\", \"b\"]").0.root.content,
        JsonContent::Array(items) if items.len() == 2
    ));
    let found = error("json\n{ \"a\": a@{ view: collapsed } }");
    assert_eq!((found.line, found.column), (2, 8));
}

#[test]
fn a_directive_in_the_document_sets_nothing() {
    let dark = "%%{init: {'theme': 'dark'}}%%";
    for (text, sets) in [
        (format!("json\n[\"{dark}\"]"), false),
        (format!("json\n[\"{dark}\"]\n{dark}"), true),
        (format!("{dark}\njson\n[1]"), true),
        ("json\n[\"dark\"]".to_owned(), false),
        (
            format!("json %% a comment\n{{\"a\": \"{dark}\"}}\ndirection TB"),
            false,
        ),
        // A text that does not parse is an error of the parser; its directives are read as they are.
        (format!("json\n[{dark}]"), true),
    ] {
        let (prepared, kind) = prepare_and_detect(&text).expect("the text is a JSON diagram");
        let read = config::read_prepared(&prepared, Some(kind)).expect("the directive is valid");
        assert_eq!(format!("{read:?}").contains("dark"), sets, "{text}");
    }
}

#[test]
fn the_canonical_json_names_only_what_is_there() {
    let (diagram, _) = read(
        "json\n{\"a\": [1, null, \"x\"], \"b\": true}\na@{ view: collapsed }\nclass b hot\nstyle a[0] fill:#f00",
    );
    assert_eq!(
        serde_json::to_value(&diagram).expect("the model serializes"),
        serde_json::json!({
            "version": ferrigura_model::CANONICAL_VERSION,
            "title": "",
            "accTitle": "",
            "accDescr": "",
            "direction": "LR",
            "classes": [],
            "root": { "content": { "object": [
                { "key": "a", "value": {
                    "content": { "array": [
                        { "content": { "number": "1" }, "styles": ["fill:#f00"] },
                        { "content": "null" },
                        { "content": { "string": "x" } },
                    ] },
                    "view": "collapsed",
                } },
                { "key": "b", "value": { "content": { "boolean": true }, "classes": ["hot"] } },
            ] } },
        })
    );
    assert_eq!(diagram.root.view, None);
    assert_eq!(JsonDiagram::default(), JsonDiagram::new());
    assert_ne!(JsonView::Collapsed, JsonView::Expanded);
}

#[test]
fn many_statements_and_values_take_linear_time() {
    let members: Vec<String> = (0..20_000)
        .map(|index| format!("\"k{index}\": [{index}]"))
        .collect();
    let statements: String = (0..20_000)
        .map(|index| format!("style k{index}[0] fill:#f00\n"))
        .collect();
    let (diagram, all) = read(&format!("json\n{{{}}}\n{statements}", members.join(",")));
    assert!(all.is_empty());
    assert_eq!(named(&diagram.root).len(), 20_000);
}
