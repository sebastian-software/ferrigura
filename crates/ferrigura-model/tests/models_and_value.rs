//! Public integration tests for canonical diagram models, [`JsObject`], and [`Value`].

use std::collections::BTreeMap;

use ferrigura_model::CANONICAL_VERSION;
use ferrigura_model::class::{ClassDiagram, ClassNamespace, ClassNode};
use ferrigura_model::er::ErDiagram;
use ferrigura_model::flowchart::FlowchartDiagram;
use ferrigura_model::gantt::GanttDiagram;
use ferrigura_model::js_object::JsObject;
use ferrigura_model::mindmap::MindmapDiagram;
use ferrigura_model::pie::PieDiagram;
use ferrigura_model::quadrant_chart::{QuadrantChartDiagram, QuadrantPoint, QuadrantStyle};
use ferrigura_model::sequence::SequenceDiagram;
use ferrigura_model::state::{
    ClickStmt, DirStmt, RelationStmt, StateDiagram, StateStmt, Statement,
};
use ferrigura_model::value::{Value, drop_iterative, with_number_text};
use ferrigura_model::xychart::{DataPoint, XyChartDiagram};
use serde::Deserialize;
use serde::de::{IgnoredAny, MapAccess, Visitor};

#[test]
fn canonical_diagram_defaults_initialize_version_and_empty_collections() {
    let class = ClassDiagram::default();
    assert_eq!(class.version, CANONICAL_VERSION);
    assert_eq!(class.direction, "TB");
    assert!(class.classes.is_empty());

    let er = ErDiagram::default();
    assert_eq!(er.version, CANONICAL_VERSION);
    assert_eq!(er.direction, "TB");
    assert!(er.entities.is_empty());

    let flowchart = FlowchartDiagram::default();
    assert_eq!(flowchart.version, CANONICAL_VERSION);
    assert_eq!(flowchart.direction, "TB");
    assert!(flowchart.vertices.is_empty());

    let gantt = GanttDiagram::default();
    assert_eq!(gantt.version, CANONICAL_VERSION);
    assert_eq!(gantt.weekday, "sunday");
    assert_eq!(gantt.weekend, "saturday");

    let mindmap = MindmapDiagram::default();
    assert_eq!(mindmap.version, CANONICAL_VERSION);
    assert!(mindmap.root.is_none());

    let pie = PieDiagram::default();
    assert_eq!(pie.version, CANONICAL_VERSION);
    assert!(!pie.show_data);
    assert!(pie.sections.is_empty());

    let quadrant = QuadrantChartDiagram::default();
    assert_eq!(quadrant.version, CANONICAL_VERSION);
    assert!(quadrant.points.is_empty());

    let sequence = SequenceDiagram::default();
    assert_eq!(sequence.version, CANONICAL_VERSION);
    assert!(sequence.actors.is_empty());

    let state = StateDiagram::default();
    assert_eq!(state.version, CANONICAL_VERSION);
    assert_eq!(state.direction, "TB");
    assert_eq!(state.layout_direction, "TB");

    let xychart = XyChartDiagram::default();
    assert_eq!(xychart.version, CANONICAL_VERSION);
    assert_eq!(xychart.orientation, "vertical");
}

#[test]
fn class_diagram_lookup_finds_declared_classes_and_namespaces() {
    let mut diagram = ClassDiagram::new();
    diagram.classes.push(ClassNode {
        id: "Account".to_owned(),
        class_type: String::new(),
        label: "Account".to_owned(),
        text: "Account".to_owned(),
        css_classes: "default".to_owned(),
        annotations: Vec::new(),
        members: Vec::new(),
        methods: Vec::new(),
        styles: Vec::new(),
        parent: Some("Billing".to_owned()),
        link: None,
        link_target: None,
        tooltip: None,
        have_callback: None,
    });
    diagram.namespaces.push(ClassNamespace {
        id: "Billing".to_owned(),
        label: "Billing".to_owned(),
        parent: None,
        explicit: true,
        classes: vec!["Account".to_owned()],
        notes: Vec::new(),
    });

    assert_eq!(
        diagram.class("Account").map(|c| c.id.as_str()),
        Some("Account")
    );
    assert!(diagram.class("Missing").is_none());
    assert_eq!(
        diagram.namespace("Billing").map(|ns| ns.id.as_str()),
        Some("Billing")
    );
    assert!(diagram.namespace("Unknown").is_none());
}

#[test]
fn state_statement_drop_drains_deep_and_nested_composite_trees_iteratively() {
    // Exercise every Statement arm inside StateStmt::drop, including deeply nested chains.
    let mut leaf = StateStmt::new("leaf", Some("default"));
    leaf.doc = Some(vec![Statement::Text("raw".to_owned())]);

    let mut target = StateStmt::new("target", None);
    target.doc = Some(vec![Statement::Dir(DirStmt {
        stmt: "dir".to_owned(),
        value: "LR".to_owned(),
    })]);

    let mut clicked = StateStmt::new("clicked", Some("default"));
    clicked.doc = Some(vec![Statement::State(StateStmt::new("inner_click", None))]);

    let mut root = StateStmt::new("root", Some("default"));
    root.doc = Some(vec![
        Statement::State(leaf),
        Statement::Relation(RelationStmt {
            stmt: "relation".to_owned(),
            state1: StateStmt::new("from", None),
            state2: target,
            description: Some("go".to_owned()),
        }),
        Statement::Click(ClickStmt {
            stmt: "click".to_owned(),
            id: clicked,
            url: "\"https://example.com\"".to_owned(),
            tooltip: String::new(),
        }),
        Statement::Click(ClickStmt {
            stmt: "click".to_owned(),
            id: StateStmt::new("plain_click", None),
            url: "\"https://example.com/plain\"".to_owned(),
            tooltip: String::new(),
        }),
    ]);

    // Also nest a state tree inside state1 of a relation and drop a deep chain on a small stack.
    let mut rel_source = StateStmt::new("rel_src", Some("default"));
    rel_source.doc = Some(vec![Statement::State(StateStmt::new("nested_src", None))]);
    let mut outer = StateStmt::new("outer", Some("default"));
    outer.doc = Some(vec![
        Statement::State(root),
        Statement::Relation(RelationStmt {
            stmt: "relation".to_owned(),
            state1: rel_source,
            state2: StateStmt::new("rel_dst", None),
            description: None,
        }),
    ]);
    drop(outer);

    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let mut chain = StateStmt::new("s0", Some("default"));
            for i in 1..2_000 {
                let mut parent = StateStmt::new(format!("s{i}"), Some("default"));
                parent.doc = Some(vec![Statement::State(chain)]);
                chain = parent;
            }
            drop(chain);
        })
        .expect("spawn thread");
    handle.join().expect("deep state drop did not overflow");
}

#[test]
fn quadrant_chart_coordinates_round_trip_finite_and_non_finite_sentinels() {
    let make_point = |x: f64, y: f64| QuadrantPoint {
        text: "p".to_owned(),
        class_name: String::new(),
        x,
        y,
        style: QuadrantStyle::default(),
    };

    for (x, y, expected_x, expected_y) in [
        (0.25, 0.75, "0.25", "0.75"),
        (f64::NAN, f64::INFINITY, "\"NaN\"", "\"Infinity\""),
        (f64::NEG_INFINITY, 0.5, "\"-Infinity\"", "0.5"),
    ] {
        let json = serde_json::to_string(&make_point(x, y)).expect("serialize point");
        assert!(json.contains(&format!("\"x\":{expected_x}")), "{json}");
        assert!(json.contains(&format!("\"y\":{expected_y}")), "{json}");

        let round_tripped: QuadrantPoint = serde_json::from_str(&json).expect("deserialize point");
        if x.is_nan() {
            assert!(round_tripped.x.is_nan());
        } else {
            assert_eq!(round_tripped.x, x);
        }
        assert_eq!(round_tripped.y, y);
    }

    let bad = r#"{"text":"p","className":"","x":"Bogus","y":0.5,"style":{}}"#;
    let err = serde_json::from_str::<QuadrantPoint>(bad).unwrap_err();
    assert!(err.to_string().contains("expected a number"), "{err}");
}

#[test]
fn xychart_data_points_round_trip_finite_null_and_sentinels() {
    let points = vec![
        DataPoint {
            x: "a".to_owned(),
            y: Some(12.5),
        },
        DataPoint {
            x: "b".to_owned(),
            y: None,
        },
        DataPoint {
            x: "c".to_owned(),
            y: Some(f64::NAN),
        },
        DataPoint {
            x: "d".to_owned(),
            y: Some(f64::INFINITY),
        },
        DataPoint {
            x: "e".to_owned(),
            y: Some(f64::NEG_INFINITY),
        },
    ];
    let json = serde_json::to_string(&points).expect("serialize data points");
    assert_eq!(
        json,
        r#"[["a",12.5],["b",null],["c","NaN"],["d","Infinity"],["e","-Infinity"]]"#
    );

    let decoded: Vec<DataPoint> = serde_json::from_str(&json).expect("deserialize data points");
    assert_eq!(decoded[0].y, Some(12.5));
    assert_eq!(decoded[1].y, None);
    assert!(decoded[2].y.is_some_and(f64::is_nan));
    assert_eq!(decoded[3].y, Some(f64::INFINITY));
    assert_eq!(decoded[4].y, Some(f64::NEG_INFINITY));

    let err = serde_json::from_str::<DataPoint>(r#"["bad","nope"]"#).unwrap_err();
    assert!(err.to_string().contains("did not match"), "{err}");
}

#[test]
fn js_object_accessors_and_iterators_preserve_ecma_key_order() {
    let empty = JsObject::new();
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);

    let mut obj = JsObject::new();
    obj.insert("b".to_owned(), Value::from("two".to_owned()));
    obj.insert("2".to_owned(), Value::Number(2.0));
    obj.insert("0".to_owned(), Value::Number(0.0));
    assert!(!obj.is_empty());
    assert_eq!(obj.len(), 3);

    let borrowed = obj.iter();
    assert_eq!(borrowed.size_hint(), (3, Some(3)));
    let borrowed_keys: Vec<&str> = (&obj).into_iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(borrowed_keys, vec!["0", "2", "b"]);

    let owned_keys: Vec<String> = obj.into_iter().map(|(k, _)| k).collect();
    assert_eq!(owned_keys, vec!["0", "2", "b"]);
}

#[test]
fn value_accessors_equality_cloning_and_number_formatting_edge_cases() {
    let mut scalar = Value::from("hello".to_owned());
    assert_eq!(scalar.get("k"), None);
    assert_eq!(scalar.get_mut("k"), None);
    assert_eq!(scalar.as_f64(), None);
    assert_eq!(scalar.as_array(), None);
    assert_eq!(scalar.as_object(), None);
    assert_eq!(scalar.as_object_mut(), None);
    assert_eq!(Value::Null.as_str(), None);

    // Same-length objects with differing keys compare unequal.
    let obj_a = Value::Object(BTreeMap::from([("a".to_owned(), Value::Number(1.0))]));
    let obj_b = Value::Object(BTreeMap::from([("b".to_owned(), Value::Number(1.0))]));
    assert_ne!(obj_a, obj_b);

    // clone_bounded replaces nested containers past max_depth with empty ones.
    let nested = Value::Object(BTreeMap::from([
        (
            "arr".to_owned(),
            Value::Array(vec![Value::Array(vec![Value::Number(1.0)])]),
        ),
        (
            "obj".to_owned(),
            Value::Object(BTreeMap::from([("inner".to_owned(), Value::Bool(true))])),
        ),
    ]));
    assert_eq!(nested.clone(), nested);
    let bounded = nested.clone_bounded(1);
    assert_eq!(bounded.get("arr"), Some(&Value::Array(Vec::new())));
    assert_eq!(bounded.get("obj"), Some(&Value::Object(BTreeMap::new())));

    // Non-fast-path Ryū fallback in with_number_text.
    let formatted = with_number_text(1.0 / 3.0, str::to_owned);
    assert_eq!(formatted, "0.3333333333333333");
}

#[test]
fn value_serde_covers_bounds_options_ignored_values_and_early_drop() {
    // Serialize null, arrays, and objects, and reject nesting beyond MAX_SERDE_DEPTH (128).
    let sample = Value::Object(BTreeMap::from([
        ("null".to_owned(), Value::Null),
        (
            "arr".to_owned(),
            Value::Array(vec![Value::Bool(true), Value::Number(2.5)]),
        ),
    ]));
    let json = serde_json::to_string(&sample).expect("serialize sample");
    assert_eq!(json, r#"{"arr":[true,2.5],"null":null}"#);

    let round_tripped: Value = serde_json::from_str(&json).expect("deserialize sample");
    assert_eq!(round_tripped, sample);

    // Positive integers (visit_u64), floats (visit_f64), and null (visit_unit) via serde_json.
    let parsed: Value = serde_json::from_str(r#"[42, -7, 3.25, null, "ok", true]"#).expect("parse");
    assert_eq!(
        parsed,
        Value::Array(vec![
            Value::Number(42.0),
            Value::Number(-7.0),
            Value::Number(3.25),
            Value::Null,
            Value::String("ok".to_owned()),
            Value::Bool(true),
        ])
    );

    // visit_none, visit_some, deserialize_option, and deserialize_ignored_any.
    let none_val: Option<Value> = serde_json::from_str("null").expect("null option");
    assert_eq!(none_val, None);
    let from_null_opt: Option<i64> = Option::deserialize(Value::Null).expect("null into Option");
    assert_eq!(from_null_opt, None);
    let from_some_opt: Option<i64> =
        Option::deserialize(Value::Number(7.0)).expect("number into Option");
    assert_eq!(from_some_opt, Some(7));
    let visited_none =
        Value::deserialize(serde::de::value::UnitDeserializer::<serde::de::value::Error>::new())
            .expect("unit");
    assert_eq!(visited_none, Value::Null);
    let ignored = IgnoredAny::deserialize(Value::Array(vec![Value::Number(1.0)])).expect("ignore");
    let _ = ignored;

    // Visitor::expecting formatting when deserializing an invalid Value source.
    let bad_err = Value::deserialize(
        serde::de::value::BytesDeserializer::<serde::de::value::Error>::new(b"raw"),
    )
    .unwrap_err();
    assert!(
        bad_err.to_string().contains("a configuration value"),
        "{bad_err}"
    );

    // Serialize depth limit for both nested arrays and nested objects.
    let mut deep_arr = Value::Null;
    let mut deep_obj = Value::Null;
    for _ in 0..130 {
        deep_arr = Value::Array(vec![deep_arr]);
        deep_obj = Value::Object(BTreeMap::from([("a".to_owned(), deep_obj)]));
    }
    assert!(serde_json::to_string(&deep_arr).is_err());
    assert!(serde_json::to_string(&deep_obj).is_err());
    assert!(Value::deserialize(deep_obj).is_err());
    drop_iterative(deep_arr);

    // Deserialize depth limit from serde_json::Value (bypasses serde_json's parser depth cap
    // so BoundedValueVisitor::visit_seq and visit_map enforce MAX_SERDE_DEPTH directly).
    let mut deep_json_arr = serde_json::Value::Null;
    let mut deep_json_obj = serde_json::Value::Null;
    for _ in 0..130 {
        deep_json_arr = serde_json::Value::Array(vec![deep_json_arr]);
        deep_json_obj = serde_json::Value::Object(serde_json::Map::from_iter([(
            "a".to_owned(),
            deep_json_obj,
        )]));
    }
    assert!(Value::deserialize(deep_json_arr).is_err());
    assert!(Value::deserialize(deep_json_obj).is_err());

    // Deserializer calling visit_none and visit_some on BoundedValueVisitor.
    struct OptionDe(Option<i64>);
    impl<'de> serde::Deserializer<'de> for OptionDe {
        type Error = serde::de::value::Error;
        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            match self.0 {
                None => visitor.visit_none(),
                Some(n) => visitor.visit_some(serde::de::value::I64Deserializer::new(n)),
            }
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf
            option unit unit_struct newtype_struct seq tuple tuple_struct map struct enum
            identifier ignored_any
        }
    }
    assert_eq!(
        Value::deserialize(OptionDe(None)).expect("none"),
        Value::Null
    );
    assert_eq!(
        Value::deserialize(OptionDe(Some(9))).expect("some"),
        Value::Number(9.0)
    );

    // Early-stop drops in Items::drop and Entries::drop (remaining items and pending value).
    let too_long_seq = Value::Array(vec![
        Value::Number(1.0),
        Value::Number(2.0),
        Value::Number(3.0),
    ]);
    assert_eq!(
        <(i64,)>::deserialize(too_long_seq).expect("prefix tuple"),
        (1,)
    );

    struct EarlyStopMap;
    impl<'de> Deserialize<'de> for EarlyStopMap {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = EarlyStopMap;
                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("a map")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                    // Trigger missing-key error first on an untouched MapAccess.
                    let missing_key = map.next_value::<Value>();
                    assert!(missing_key.is_err());
                    // Read one key without consuming its value, leaving both `value` and remaining
                    // entries for Entries::drop to clean up iteratively.
                    let _ = map.next_key::<String>()?;
                    Ok(EarlyStopMap)
                }
            }
            deserializer.deserialize_map(V)
        }
    }
    let multi_entry = Value::Object(BTreeMap::from([
        ("a".to_owned(), Value::Number(1.0)),
        ("b".to_owned(), Value::Number(2.0)),
    ]));
    let _ = EarlyStopMap::deserialize(multi_entry).expect("early stop map");
}

#[test]
fn a_json_document_has_one_canonical_form() {
    use ferrigura_model::json::{
        JsonClass, JsonContent, JsonDiagram, JsonMember, JsonValue, JsonView,
    };

    let text = JsonValue::from(JsonContent::String("t".to_owned()));
    let list = JsonContent::Array(vec![
        JsonContent::Null.into(),
        JsonContent::Boolean(true).into(),
        JsonContent::Number("1.50".to_owned()).into(),
    ]);
    let member = |key: &str, value| JsonMember {
        key: key.to_owned(),
        value,
    };
    let document = JsonContent::Object(vec![
        member("a", text),
        member(
            "b",
            JsonValue {
                classes: vec!["hot".to_owned()],
                styles: vec!["fill:#f00".to_owned()],
                view: Some(JsonView::Collapsed),
                ..list.clone().into()
            },
        ),
    ]);
    assert_eq!(document.entry_count(), Some(2));
    assert_eq!(list.entry_count(), Some(3));
    assert_eq!(JsonContent::Null.entry_count(), None);

    let diagram = JsonDiagram {
        classes: vec![JsonClass {
            ids: vec!["hot".to_owned()],
            styles: vec!["color:#111".to_owned()],
        }],
        root: document.into(),
        ..JsonDiagram::default()
    };
    let json = serde_json::json!({
        "version": ferrigura_model::CANONICAL_VERSION,
        "title": "",
        "accTitle": "",
        "accDescr": "",
        "direction": "LR",
        "classes": [{ "ids": ["hot"], "styles": ["color:#111"] }],
        "root": { "content": { "object": [
            { "key": "a", "value": { "content": { "string": "t" } } },
            { "key": "b", "value": {
                "content": { "array": [
                    { "content": "null" },
                    { "content": { "boolean": true } },
                    { "content": { "number": "1.50" } },
                ] },
                "classes": ["hot"],
                "styles": ["fill:#f00"],
                "view": "collapsed",
            } },
        ] } },
    });
    assert_eq!(serde_json::to_value(&diagram).unwrap(), json);
    assert_eq!(
        serde_json::from_value::<JsonDiagram>(json).unwrap(),
        diagram
    );
}

#[test]
fn the_values_of_a_yaml_document_have_one_canonical_form() {
    use ferrigura_model::json::{JsonAlias, JsonContent, JsonTarget, JsonValue};

    let alias = |name: &str, target| {
        JsonValue::from(JsonContent::Alias(JsonAlias {
            name: name.to_owned(),
            target,
        }))
    };
    let copy = JsonTarget::Content(Box::new(JsonContent::Literal("a\nb\n".to_owned())));
    let list = JsonValue::from(JsonContent::Array(vec![
        JsonContent::Literal("a\nb\n".to_owned()).into(),
        alias("text", copy),
        alias("list", JsonTarget::Value(0)),
        alias("key", JsonTarget::Key),
    ]));
    assert_eq!(list.content.entry_count(), Some(4));
    assert_eq!(
        alias("list", JsonTarget::Value(0)).content.entry_count(),
        None
    );

    let json = serde_json::json!({ "content": { "array": [
        { "content": { "literal": "a\nb\n" } },
        { "content": { "alias": {
            "name": "text",
            "target": { "content": { "literal": "a\nb\n" } },
        } } },
        { "content": { "alias": { "name": "list", "target": { "value": 0 } } } },
        { "content": { "alias": { "name": "key", "target": "key" } } },
    ] } });
    assert_eq!(serde_json::to_value(&list).unwrap(), json);
    assert_eq!(serde_json::from_value::<JsonValue>(json).unwrap(), list);
}
