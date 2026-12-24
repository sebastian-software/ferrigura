//! Integration tests covering edge cases across the state, quadrantChart, gantt, sequence,
//! mindmap, ER, and xychart parsers.

use ferrigura_model::value::Value;
use ferrigura_syntax::{er, gantt, mindmap, preprocess, quadrant_chart, sequence, state, xychart};

fn obj(pairs: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let mut map = Value::Object(Default::default());
    if let Value::Object(ref mut m) = map {
        for (k, v) in pairs {
            m.insert(k.to_owned(), v);
        }
    }
    map
}

#[test]
fn state_parser_styles_classes_and_sanitize_state_id() {
    // sanitize_state_id preserves `<generated:N>` placeholders while sanitizing surrounding text.
    assert_eq!(
        state::sanitize_state_id("<generated:0>_start"),
        "<generated:0>_start"
    );
    assert_eq!(
        state::sanitize_state_id("a<generated:12><b>b</b>"),
        "a<generated:12><b>b</b>"
    );
    assert_eq!(
        state::sanitize_state_id("x<generated:1><script>evil()</script>y"),
        "x<generated:1>y"
    );
    assert_eq!(state::sanitize_state_id("<generated:bad>"), "");
    assert_eq!(state::sanitize_state_id("<generated:>"), "");
    assert_eq!(state::sanitize_state_id("<generated:12"), "");

    // Style statements (comma-separated ids + semicolon stripping), classDef with color/fill
    // text_styles, class application, direction, composite states, and error paths.
    let src = "\
---
title: State Coverage
---
stateDiagram-v2
  direction RL
  classDef warn fill:#f00;stroke:#111,color:#fff
  classDef emptyClass
  S1 --> S2 : go
  style S1,S2 fill:#0f0,stroke:#000
  class S1,S2 warn
";
    let diag = state::parse(src).expect("parse state diagram");
    assert_eq!(diag.title, "State Coverage");
    assert_eq!(diag.direction, "RL");
    assert!(
        diag.states
            .iter()
            .any(|s| s.id == "S1" && !s.styles.is_empty())
    );
    assert!(
        diag.classes
            .iter()
            .any(|c| c.id == "warn" && !c.text_styles.is_empty())
    );

    // Error paths: incomplete style/classDef/note statements.
    for bad in [
        "stateDiagram-v2\n  style\n",
        "stateDiagram-v2\n  classDef\n",
        "stateDiagram-v2\n  note \"x\" bad\n",
        "stateDiagram-v2\n  state S {\n",
    ] {
        assert!(
            state::parse(bad).is_err(),
            "expected state error for {bad:?}"
        );
    }
}

#[test]
fn quadrant_chart_accessibility_markdown_classes_and_errors() {
    let src = "\
  quadrantChart
  %% leading comment
  title Reach and engagement
  accTitle: Quadrant Accessible Title
  accDescr: Single line descr
  accDescr {
    Multi line
    accessible description
  }
  x-axis Low --> High
  y-axis Low --> High
  quadrant-1 Expand
  quadrant-2 Promote
  quadrant-3 Re-evaluate
  quadrant-4 Improve
  classDef c1 color: #ff0000, radius: 10
  classDef c1 color: #00ff00, radius: 12
  \"`Markdown Point`\":::c1: [0.3, 0.7]
  \"Quoted Point\": [0.8, 0.2] radius: 8, color: #0000ff
";
    let diag = quadrant_chart::parse(src).expect("parse quadrant chart");
    assert_eq!(diag.title, "Reach and engagement");
    assert_eq!(diag.acc_title, "Quadrant Accessible Title");
    assert!(diag.acc_descr.contains("Multi line"));
    assert_eq!(diag.points.len(), 2);
    assert_eq!(diag.classes.len(), 1);

    // Leading comment with character before %% + syntax errors.
    assert!(quadrant_chart::parse("notQuadrant\n").is_err());
    assert!(quadrant_chart::parse("quadrantChart\n  A: [0.2, 0.4] extra!\n").is_err());
    assert!(quadrant_chart::parse("quadrantChart\n  : [0.2, 0.4]\n").is_err());
}

#[test]
fn gantt_directives_clicks_excludes_and_is_invalid_date() {
    let src = "\
---
title: Front Matter Gantt
---
gantt
  dateFormat YYYY-MM-DD
  axisFormat %Y-%m-%d
  tickInterval 1day
  todayMarker off
  topAxis
  inclusiveEndDates
  weekday monday
  weekend friday
  includes 2024-01-06
  excludes weekends, 2024-01-03
  accTitle: Gantt Acc Title
  accDescr: Single line acc
  accDescr {
    Multi line acc
  }
  section Core
  Task One :t1, 2024-01-01, 5d
  Task Two :t2, after t1, 2d
  click t1 href \"https://example.com\" call cb1(1, 2)
  click t2 call cb2(arg) href \"https://example.org\"
";
    let diag = gantt::parse_with(
        src,
        gantt::Options {
            now: 1_704_067_200_000,
        },
    )
    .expect("parse gantt");
    assert_eq!(diag.title, "Front Matter Gantt");
    assert_eq!(diag.axis_format, "%Y-%m-%d");
    assert_eq!(diag.tick_interval.as_deref(), Some("1day"));
    assert_eq!(diag.today_marker, "off");
    assert!(diag.top_axis);
    assert!(diag.inclusive_end_dates);
    assert_eq!(diag.tasks.len(), 2);

    // Public is_invalid_date helper on excluded date (2024-01-03), included weekend (2024-01-06),
    // normal day (2024-01-02), and unsupported dayjs format token (`w`).
    let jan2 = 1_704_153_600_000.0;
    let jan3 = 1_704_240_000_000.0;
    let jan6 = 1_704_499_200_000.0;
    assert_eq!(gantt::is_invalid_date(&diag, jan2), Ok(false));
    assert_eq!(gantt::is_invalid_date(&diag, jan3), Ok(true));
    assert_eq!(gantt::is_invalid_date(&diag, jan6), Ok(false));

    // An invalid date is on no weekend and has no date; its day name is dayjs's `Invalid Date`.
    assert_eq!(gantt::is_invalid_date(&diag, f64::NAN), Ok(false));
    let mut invalid_excluded = diag.clone();
    invalid_excluded.excludes.push("invalid date".to_owned());
    assert_eq!(
        gantt::is_invalid_date(&invalid_excluded, f64::NAN),
        Ok(true)
    );
    assert_eq!(gantt::is_invalid_date(&invalid_excluded, jan2), Ok(false));

    let mut bad_fmt_diag = diag.clone();
    bad_fmt_diag.date_format = "w".to_owned();
    assert!(gantt::is_invalid_date(&bad_fmt_diag, jan2).is_err());

    // Error paths: click without call/href, unclosed accDescr, bad dateFormat token `z`/`w` in parse.
    for bad in [
        "gantt\n  click t1\n",
        "gantt\n  accDescr {\n    unclosed\n",
        "gantt\n  dateFormat YYYY-MM-DD z\n  Task :a1, 2024-01-01 UTC, 1d\n",
        "gantt\n  excludes weekends\n  dateFormat w\n  Task :a1, 2024-01-01, 2d\n",
    ] {
        assert!(
            gantt::parse(bad).is_err(),
            "expected gantt error for {bad:?}"
        );
    }
}

#[test]
fn sequence_boxes_colors_autonumber_links_and_yaml_metadata() {
    let src = "\
sequenceDiagram
  autonumber 10 5
  box rgba(255, 0, 0, 0.2) Red Team
    participant Alice
  end
  box hsl(120, 50%, 50%) Green Team
    actor Bob
  end
  participant Meta@{ \"alias\": [1, true, null] }
  participant Meta2@{ \"alias\": \"ok\" }
  create destroy Temp
  Alice->>Temp: Spawn
  Alice->>Bob: First
  autonumber off
  Bob-->>Alice: Second
  autonumber 1
  Alice->>Meta: Third
  links Alice: [\"a\", \"b\"]
  links Bob: \"xy\"
  properties Alice: {\"role\": \"lead\"}
  links Meta: not-json
";
    let diag = sequence::parse(src).expect("parse sequence diagram");
    assert_eq!(diag.boxes.len(), 2);
    assert!(diag.actors.len() >= 3);

    // Same participant in two different boxes triggers the reference box conflict error.
    let conflict = "\
sequenceDiagram
  box BoxOne
    participant Alice
  end
  box BoxTwo
    participant Alice
  end
";
    let err = sequence::parse(conflict).unwrap_err();
    assert!(
        err.message.contains("BoxOne") && err.message.contains("BoxTwo"),
        "{err}"
    );

    // Also test unnamed box conflict (hits `box_name` fallback "undefined") and note error.
    let unnamed_conflict = "\
sequenceDiagram
  box
    participant Alice
  end
  box
    participant Alice
  end
";
    let err = sequence::parse(unnamed_conflict).unwrap_err();
    assert!(err.message.contains("undefined"), "{err}");
    assert!(sequence::parse("sequenceDiagram\n  note invalid\n").is_err());
    assert!(sequence::parse("sequenceDiagram\n  box B\n    Alice->>Bob: hi\n  end\n").is_err());
}

#[test]
fn mindmap_markdown_shapes_and_config_padding_coercions() {
    let src = "\
---
title: Mindmap Coverage
---
mindmap
  root((\"`Markdown Root`\"))
    child1(Rounded)
      ::icon(fa fa-book)
      :::highlight
    child2[Square]
    child3)Cloud(
    child4{{Hexagon}}
    child5))Bang((
";
    let diag = mindmap::parse(src).expect("parse mindmap");
    assert!(diag.root.is_some());
    // Lone `}` inside a node hits `dot_run` in mindmap::scanner.
    assert!(mindmap::parse("mindmap\n  root(a}b)\n").is_err());

    // Exercise `to_number`, `to_js_string`, and `number_to_string` across all Value variants.
    let prepared = preprocess::prepare(src).expect("prepare mindmap");
    for padding in [
        Value::Null,
        Value::Bool(true),
        Value::Bool(false),
        Value::Number(12.0),
        Value::String("14".to_owned()),
        Value::Array(vec![
            Value::Null,
            Value::Bool(true),
            Value::Number(0.0),
            Value::Number(f64::NAN),
            Value::Number(f64::INFINITY),
            Value::Number(f64::NEG_INFINITY),
            Value::Number(5.0),
            Value::String("x".to_owned()),
            obj([]),
        ]),
        obj([]),
    ] {
        let cfg = obj([("mindmap", obj([("padding", padding)]))]);
        assert!(mindmap::parse_prepared(&prepared, &cfg).is_ok());
    }
}

#[test]
fn er_and_xychart_edge_cases() {
    // ER diagram with front matter title, direction, classDef with color (text_styles),
    // styles & classes on entities, and direct ErDb helpers.
    let er_src = "\
---
title: ER Coverage
---
erDiagram
  direction LR
  classDef hot fill:#f00,color:#fff
  CUSTOMER ||--o{ ORDER : places
  CUSTOMER {
    int id PK \"primary key\"
    string name UK
  }
  class CUSTOMER hot
  style CUSTOMER stroke:#333
";
    let diag = er::parse(er_src).expect("parse ER diagram");
    assert_eq!(diag.title, "ER Coverage");
    assert_eq!(diag.direction, "LR");
    assert_eq!(diag.classes.len(), 1);
    assert!(!diag.classes[0].text_styles.is_empty());

    // Direct ErDb public accessors (`get_direction`, `get_classes`, `get_entity`, `clear`).
    let mut er_db = er::ErDb::new();
    er_db.set_direction("RL");
    assert_eq!(er_db.get_direction(), "RL");
    er_db.add_class(&["c".to_owned()], &["fill:#f00".to_owned()]);
    er_db.add_class(&["c".to_owned()], &["color:#fff".to_owned()]);
    assert_eq!(er_db.get_classes().len(), 1);
    er_db.add_entity("USER", "User");
    assert!(er_db.get_entity("USER").is_some());
    assert!(er_db.get_relationships().is_empty());
    er_db.clear();
    assert_eq!(er_db.get_direction(), "RL");
    assert!(er_db.get_classes().is_empty());

    // XYChart horizontal orientation, quotes, title, accTitle, accDescr, and errors.
    let xy_src = "\
xychart-beta horizontal
  title \"Quarterly Sales\"
  accTitle: XY Acc Title
  accDescr: Single line
  accDescr {
    Multi line
    xy description
  }
  x-axis \"Quarter\" [\"Q1\", \"Q2\", \"Q3\"]
  y-axis \"Revenue\" 0 --> 100
  bar \"Actual\" [20, 50, 80]
  line \"Target\" [25, 45, 75]
";
    let xy = xychart::parse(xy_src).expect("parse xychart");
    assert_eq!(xy.title, "Quarterly Sales");
    assert_eq!(xy.plots.len(), 2);

    assert!(xychart::parse("xychart-beta\n  bar [1, ]\n").is_err());
    assert!(xychart::parse("xychart-beta\n  x-axis 10 --> bad\n").is_err());
}
