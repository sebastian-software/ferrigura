//! Public integration tests for the `js-yaml` `JSON_SCHEMA` YAML reader (`ferrigura_syntax::yaml`).

use ferrigura_model::value::Value;
use ferrigura_syntax::yaml::{self, Yaml};

#[test]
fn yaml_helpers_conversion_and_error_formatting() {
    let sample = Yaml::Mapping(vec![
        ("null".to_owned(), Yaml::Null),
        ("t".to_owned(), Yaml::Bool(true)),
        ("f".to_owned(), Yaml::Bool(false)),
        ("n".to_owned(), Yaml::Number(42.5)),
        ("z".to_owned(), Yaml::Number(0.0)),
        ("s".to_owned(), Yaml::String("hi".to_owned())),
        (
            "seq".to_owned(),
            Yaml::Sequence(vec![
                Yaml::Null,
                Yaml::Number(1.0),
                Yaml::String("a".to_owned()),
            ]),
        ),
    ]);
    assert_eq!(Yaml::Null.js_string(), "null");
    assert_eq!(Yaml::Bool(true).js_string(), "true");
    assert_eq!(Yaml::Number(3.5).js_string(), "3.5");
    assert_eq!(sample.js_string(), "[object Object]");
    assert_eq!(
        Yaml::Sequence(vec![
            Yaml::Null,
            Yaml::Bool(false),
            Yaml::String("x".to_owned())
        ])
        .js_string(),
        ",false,x"
    );

    assert_eq!(Yaml::Null.truthy_string(), None);
    assert_eq!(Yaml::Bool(false).truthy_string(), None);
    assert_eq!(Yaml::Bool(true).truthy_string(), Some("true".to_owned()));
    assert_eq!(Yaml::Number(0.0).truthy_string(), None);
    assert_eq!(Yaml::Number(f64::NAN).truthy_string(), None);
    assert_eq!(Yaml::Number(2.0).truthy_string(), Some("2".to_owned()));
    assert_eq!(Yaml::String(String::new()).truthy_string(), None);
    assert_eq!(
        Yaml::String("ok".to_owned()).truthy_string(),
        Some("ok".to_owned())
    );
    assert_eq!(
        Yaml::Sequence(Vec::new()).truthy_string(),
        Some(String::new())
    );
    assert_eq!(sample.truthy_string(), Some("[object Object]".to_owned()));

    let converted = Value::from(&sample);
    assert_eq!(converted.get("null"), Some(&Value::Null));
    assert_eq!(converted.get("t"), Some(&Value::Bool(true)));
    assert_eq!(converted.get("n"), Some(&Value::Number(42.5)));

    let err = yaml::load("a: 1\0b").unwrap_err();
    let rendered = err.to_string();
    assert!(rendered.contains("line 1, column 4"), "{rendered}");
    assert!(rendered.contains("null byte"), "{rendered}");

    assert!(yaml::is_limit_or_cycle_error(
        "a collection that contains itself has no tree"
    ));
    assert!(yaml::is_limit_or_cycle_error(
        "invalid front matter: YAML alias expansion exceeded size limit"
    ));
    assert!(yaml::is_limit_or_cycle_error(
        "YAML alias expansion exceeded nesting limit"
    ));
    assert!(!yaml::is_limit_or_cycle_error("unexpected end of stream"));
}

#[test]
fn yaml_directives_bom_documents_and_explicit_tags() {
    // BOM removal + %YAML 1.2 + %TAG + document markers + explicit JSON_SCHEMA tags.
    let doc = "\u{FEFF}%YAML 1.2\n%TAG !y! tag:yaml.org,2002:\n---\nstr_empty: !!str\nstr_num: !!str 123\nseq_empty: !!seq\nmap_empty: !!map\nnull_tag: !!null\nbool_tag: !!bool true\nint_tag: !!int 0x10\nfloat_tag: !!float .inf\nneg_inf: -.inf\nnan_val: .nan\nverbatim: !<tag:yaml.org,2002:str> hello\nnamed: !y!str world\n...\n";
    let parsed = yaml::load(doc).expect("valid yaml with directives and tags");
    let Some(Yaml::Mapping(pairs)) = parsed else {
        panic!("expected mapping");
    };
    let get = |k: &str| pairs.iter().find(|(key, _)| key == k).map(|(_, v)| v);
    assert_eq!(get("str_empty"), Some(&Yaml::String(String::new())));
    assert_eq!(get("str_num"), Some(&Yaml::String("123".to_owned())));
    assert_eq!(get("seq_empty"), Some(&Yaml::Sequence(Vec::new())));
    assert_eq!(get("map_empty"), Some(&Yaml::Mapping(Vec::new())));
    assert_eq!(get("null_tag"), Some(&Yaml::Null));
    assert_eq!(get("bool_tag"), Some(&Yaml::Bool(true)));
    assert_eq!(get("int_tag"), Some(&Yaml::Number(16.0)));
    assert_eq!(get("float_tag"), Some(&Yaml::Number(f64::INFINITY)));
    assert_eq!(get("neg_inf"), Some(&Yaml::Number(f64::NEG_INFINITY)));
    assert!(matches!(get("nan_val"), Some(Yaml::Number(n)) if n.is_nan()));
    assert_eq!(get("verbatim"), Some(&Yaml::String("hello".to_owned())));
    assert_eq!(get("named"), Some(&Yaml::String("world".to_owned())));

    // Directive & tag error cases.
    for bad in [
        "%YAML 1.2 extra\n---\na: 1\n",
        "%YAML 2.0\n---\na: 1\n",
        "%YAML 1.1\n%YAML 1.2\n---\na: 1\n",
        "%YAML nope\n---\na: 1\n",
        "%TAG !e!\n---\na: 1\n",
        "%TAG bad tag:x\n---\na: 1\n",
        "%TAG !e! tag:a\n%TAG !e! tag:b\n---\na: 1\n",
        "%TAG !e! %zz\n---\na: 1\n",
        "%YAML 1.2\na: 1\n",
        "a: 1\n---\nb: 2\n",
        "a: !!unknown 1\n",
        "a: !undeclared!foo 1\n",
        "a: !<tag:yaml.org,2002:str\n",
        "a: !!int [1]\n",
        "a: !!seq 123\n",
        "a: !!map [1]\n",
        "a: !!bool maybe\n",
        "a: !!int nope\n",
        "a: !!float nope\n",
        "a: 1\n... trailing\n",
        "a: \u{0007}\n",
    ] {
        assert!(yaml::load(bad).is_err(), "expected error for {bad:?}");
    }
}

#[test]
fn yaml_block_scalars_quoted_escapes_and_flow_collections() {
    // Literal and folded block scalars with chomping (-, +) and explicit indentation indicators.
    let block = "\
lit_strip: |-
  line1
  line2

lit_keep: |+
  kept


lit_indent: |2
    indented
  plain
fold_basic: >
  para one
  continued

  para two

    more indented
    still indented

  tail
fold_strip: >2-
    folded
";
    let Some(Yaml::Mapping(pairs)) = yaml::load(block).expect("block scalars") else {
        panic!("expected mapping");
    };
    let get = |k: &str| pairs.iter().find(|(key, _)| key == k).map(|(_, v)| v);
    assert_eq!(
        get("lit_strip"),
        Some(&Yaml::String("line1\nline2".to_owned()))
    );
    assert_eq!(
        get("lit_keep"),
        Some(&Yaml::String("kept\n\n\n".to_owned()))
    );
    assert_eq!(
        get("lit_indent"),
        Some(&Yaml::String("  indented\nplain\n".to_owned()))
    );
    assert_eq!(
        get("fold_strip"),
        Some(&Yaml::String("  folded".to_owned()))
    );
    assert!(matches!(get("fold_basic"), Some(Yaml::String(s)) if s.contains("para one continued")));

    // Invalid block scalar headers.
    for bad in [
        "a: |0\n  x\n",
        "a: |--\n  x\n",
        "a: |23\n  x\n",
        "a: |abc\n  x\n",
    ] {
        assert!(yaml::load(bad).is_err(), "expected error for {bad:?}");
    }

    // All double-quoted YAML escapes (simple, hex \x, BMP \u, astral \U, lone surrogate, escaped line break).
    let escaped = r#"
all: "\0\a\b\t\n\v\f\r\e\"\/\\\N\_\L\P\x41\u0042\U0001F600"
surrogate: "\uD800"
folded: "hello \
  world
  next

  para"
single: 'it''s
  split

  again'
"#;
    let Some(Yaml::Mapping(pairs)) = yaml::load(escaped).expect("quoted escapes") else {
        panic!("expected mapping");
    };
    let get = |k: &str| pairs.iter().find(|(key, _)| key == k).map(|(_, v)| v);
    let Some(Yaml::String(all)) = get("all") else {
        panic!("expected string");
    };
    assert!(all.contains('\0'));
    assert!(all.contains('\u{0085}'));
    assert!(all.contains('\u{00A0}'));
    assert!(all.contains('\u{2028}'));
    assert!(all.contains('\u{2029}'));
    assert!(all.ends_with("AB😀"));
    assert_eq!(get("surrogate"), Some(&Yaml::String("\u{FFFD}".to_owned())));
    assert_eq!(
        get("folded"),
        Some(&Yaml::String("hello world next\npara".to_owned()))
    );
    assert_eq!(
        get("single"),
        Some(&Yaml::String("it's split\nagain".to_owned()))
    );

    // Invalid escapes and unterminated quotes.
    for bad in [
        r#"a: "\q""#,
        r#"a: "\xZZ""#,
        r#"a: "\u12""#,
        r#"a: "\U1234""#,
        r#"a: "unterminated"#,
        "a: 'unterminated",
    ] {
        assert!(yaml::load(bad).is_err(), "expected error for {bad:?}");
    }

    // Flow sequences with implicit pairs, nulls, complex keys, and anchors/aliases.
    let flow = "\
seq: [a, b: 1, {? k : v}, &a [1, 2], *a]
explicit:
  ? [1, 2]
  : arr_key
  ? true
  : bool_key
  ? 3.5
  : num_key
  ? null
  : null_key
  ? {x: 1}
  : map_key
";
    let parsed = yaml::load(flow).expect("flow and complex keys");
    assert!(matches!(parsed, Some(Yaml::Mapping(_))));
}

#[test]
fn yaml_anchors_aliases_cycles_duplicate_keys_and_limits() {
    // Alias with properties, unknown alias, duplicate key, cyclic anchor, and nesting limit.
    for bad in [
        "a: &x 1\nb: !!str *x\n",
        "a: *missing\n",
        "a: 1\na: 2\n",
        "{a: 1, a: 2}\n",
        "a: &self\n  child: *self\n",
        "a: &s [ *s ]\n",
        "{a: 1 b: 2}\n",
        "[1, 2\n",
        "{a: 1\n",
    ] {
        assert!(yaml::load(bad).is_err(), "expected error for {bad:?}");
    }

    // Parse nesting exceeding MAX_DEPTH (100).
    let deep = format!("{}1{}", "[".repeat(105), "]".repeat(105));
    assert!(yaml::load(&deep).is_err());

    // Exponential alias expansion (billion laughs) hits expansion limit cleanly.
    let mut bomb = String::from("a0: &a0 [1, 2]\n");
    for i in 1..=20 {
        bomb.push_str(&format!("a{i}: &a{i} [*a{}, *a{}]\n", i - 1, i - 1));
    }
    let err = yaml::load(&bomb).unwrap_err();
    assert!(yaml::is_limit_or_cycle_error(&err.message), "{err}");

    // Deep alias chain hits expansion depth limit (MAX_EXPANDED_DEPTH = 200).
    let mut chain = String::from("a0: &a0 [1]\n");
    for i in 1..=110 {
        chain.push_str(&format!("a{i}: &a{i} [[*a{}]]\n", i - 1));
    }
    let err = yaml::load(&chain).unwrap_err();
    assert!(yaml::is_limit_or_cycle_error(&err.message), "{err}");

    // String-heavy alias expansion hits the expanded byte budget before the node budget.
    let big = "x".repeat(4096);
    let mut byte_bomb = format!("s0: &s0 \"{big}\"\n");
    for i in 1..=10 {
        byte_bomb.push_str(&format!("s{i}: &s{i} [*s{}, *s{}]\n", i - 1, i - 1));
    }
    let err = yaml::load(&byte_bomb).unwrap_err();
    assert!(yaml::is_limit_or_cycle_error(&err.message), "{err}");

    // Additional YAML grammar paths: CRLF/CR breaks, directive comments/unknown/empty,
    // multiline plain folding, null sequence entries, consecutive explicit keys, block scalar
    // header comments, nested anchored keys (transaction commit), and tag/mapping syntax errors.
    let extra_valid = "%YAML 1.2 # version comment\r\n%CUSTOM arg1 arg2\r\n---\r\n\
        plain_fold: hello\r\n  world\r\n\r\n  next\r\n\
        null_seq:\r\n  -\r\n  - 1\r\n\
        explicit_null:\r\n  ? first\r\n  ? second\r\n  : val\r\n\
        block_comment: |   # comment after header\r\n  line\r\n\
        &outer outer_k:\r\n  &inner inner_k: 42\r\n\
        non_specific: ! 123\r\n\
        question_tag: !<?> 42\r\n";
    let parsed = yaml::load(extra_valid).expect("extra valid yaml");
    assert!(matches!(parsed, Some(Yaml::Mapping(_))));
    assert!(yaml::load("a: 1\rb: 2\r").is_ok());

    for bad in [
        "% \n---\na: 1\n",
        "a: !<bad space> 1\n",
        "a: !<tag:%ZZ> 1\n",
        "a: !bad$!foo 1\n",
        "a: !!foo!bar 1\n",
        "a: !!str[ 1\n",
        "a: !a !b 1\n",
        "a: !<?> [1]\n",
        "\"k\":1\n",
        "a: |  trailing\n  x\n",
        ": orphan\n",
        "a: 1\n\t b: 2\n",
    ] {
        assert!(yaml::load(bad).is_err(), "expected error for {bad:?}");
    }
}
