//! End-to-end rendering integration tests for pie, gantt, sequence, xychart, and quadrantChart
//! across light, dark, adaptive, neo, and animated rendering configurations.

use ferrigura_model::config::{defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::animation::Animation;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::gantt::GanttSection;
use ferrigura_render::style::Tone;
use ferrigura_render::{gantt, pie, quadrant_chart, sequence, xychart};
use ferrigura_syntax::{
    gantt as gantt_syntax, pie as pie_syntax, quadrant_chart as quad_syntax,
    sequence as seq_syntax, xychart as xy_syntax,
};

const JAN_1_2014: i64 = 1_388_534_400_000;

fn setup(
    look: &str,
    theme: Theme,
    mutate: impl FnOnce(&mut Value),
) -> (
    ferrigura_model::config::MermaidConfig,
    Globals,
    ThemeTokens,
    ThemeTokens,
) {
    let mut val = defaults();
    if let Some(map) = val.as_object_mut() {
        map.insert("look".to_owned(), Value::String(look.to_owned()));
    }
    mutate(&mut val);
    let config = typed(&val).expect("valid config");
    let globals = Globals::of(&config);
    let light = ThemeTokens::from_value(&theme.variables(None));
    let dark = ThemeTokens::from_value(&Theme::ReduxDarkColor.variables(None));
    (config, globals, light, dark)
}

fn assert_valid_svg(svg: &str, label: &str) {
    assert!(svg.starts_with("<svg "), "{label}: missing <svg");
    assert!(svg.ends_with("</svg>"), "{label}: missing </svg>");
    assert!(svg.contains("viewBox="), "{label}: missing viewBox");
}

#[test]
fn pie_renders_solid_ring_bottom_legend_adaptive_animated_and_edge_cases() {
    // 14 slices exercise the 12-color wraparound, showData, title, and accessibility metadata.
    let mut many = String::from(
        "pie showData\n  title Market Share\n  accTitle: Pie Title\n  accDescr: Pie Description\n",
    );
    for i in 1..=14 {
        many.push_str(&format!("  \"Slice {i}\" : {i}\n"));
    }
    let diag = pie_syntax::parse(&many).expect("parse pie");

    for (label, legend_pos, use_ring, adaptive, animate) in [
        ("pie-classic", "right", false, false, false),
        ("pie-ring", "right", true, false, false),
        ("pie-ring-adaptive", "right", true, true, false),
        ("pie-ring-animated", "right", true, false, true),
        ("pie-classic-animated", "right", false, false, true),
        ("pie-bottom-legend", "bottom", true, false, false),
    ] {
        let (config, globals, light, dark) = setup("classic", Theme::ReduxColor, |val| {
            if let Some(pie_cfg) = val.get_mut("pie").and_then(Value::as_object_mut) {
                pie_cfg.insert(
                    "legendPosition".to_owned(),
                    Value::String(legend_pos.to_owned()),
                );
            }
        });
        let ctx = Context {
            fonts: None,
            diagram: &diag,
            section: &config.pie,
            globals: &globals,
            theme: ThemeView {
                light: &light,
                dark: adaptive.then_some(&dark),
            },
            id: "pie",
        };
        let anim = animate.then(Animation::default);
        let svg =
            pie::render_with_ring(&ctx, anim, use_ring).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_valid_svg(&svg, label);
    }

    // Single-slice full circle (360 degrees) and small/tiny slices.
    let single = pie_syntax::parse("pie\n  \"All\" : 100\n").expect("single slice pie");
    let (config, globals, light, _) = setup("classic", Theme::ReduxColor, |_| {});
    let ctx = Context {
        fonts: None,
        diagram: &single,
        section: &config.pie,
        globals: &globals,
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        id: "pie_single",
    };
    assert_valid_svg(
        &pie::render(&ctx).expect("single slice classic"),
        "pie-single",
    );
    assert_valid_svg(
        &pie::render_with_ring(&ctx, None, true).expect("single slice ring"),
        "pie-single-ring",
    );
}

#[test]
fn gantt_renders_all_task_states_milestones_verts_excludes_tones_and_animation() {
    let src = "\
gantt
  title Release Roadmap
  accTitle: Gantt Accessible Title
  accDescr: Gantt Accessible Description
  dateFormat YYYY-MM-DD
  axisFormat %b %d
  tickInterval 2day
  topAxis
  excludes weekends, 2014-01-08
  todayMarker stroke-width:3px,stroke:#f00
  section Planning
  Completed task :done, p1, 2014-01-01, 2d
  Active task    :active, p2, after p1, 3d
  Critical task  :crit, p3, after p2, 2d
  Crit done      :crit, done, p4, 2014-01-01, 1d
  Crit active    :crit, active, p5, after p4, 2d
  Kickoff        :milestone, m1, 2014-01-03, 0d
  Freeze         :vert, v1, 2014-01-07, 0d
  section Delivery
  Very long task label outside bar :d1, 2014-01-06, 1d
  Linked task :d2, after d1, 4d
  click d2 href \"https://example.com\"
";
    let diag = gantt_syntax::parse_with(src, gantt_syntax::Options { now: JAN_1_2014 })
        .expect("parse gantt");

    for (label, theme, tone, adaptive, compact, animate) in [
        (
            "gantt-compact",
            Theme::ReduxColor,
            Tone::Light,
            false,
            true,
            false,
        ),
        (
            "gantt-light",
            Theme::ReduxColor,
            Tone::Light,
            false,
            false,
            false,
        ),
        (
            "gantt-dark",
            Theme::ReduxDarkColor,
            Tone::Dark,
            false,
            false,
            false,
        ),
        (
            "gantt-adaptive",
            Theme::ReduxColor,
            Tone::Light,
            true,
            false,
            false,
        ),
        (
            "gantt-animated",
            Theme::ReduxColor,
            Tone::Light,
            false,
            false,
            true,
        ),
    ] {
        let (config, globals, light, dark) = setup("classic", theme, |val| {
            if compact && let Some(g) = val.get_mut("gantt").and_then(Value::as_object_mut) {
                g.insert(
                    "displayMode".to_owned(),
                    Value::String("compact".to_owned()),
                );
            }
        });
        let section = GanttSection {
            config: &config.gantt,
            now: JAN_1_2014 + 3 * 86_400_000,
            tone,
        };
        let ctx = Context {
            fonts: None,
            diagram: &diag,
            section: &section,
            globals: &globals,
            theme: ThemeView {
                light: &light,
                dark: adaptive.then_some(&dark),
            },
            id: "gantt",
        };
        let svg = if animate {
            gantt::render_with_animation(&ctx, Some(Animation::default()))
        } else {
            gantt::render(&ctx)
        }
        .unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_valid_svg(&svg, label);
    }
}

#[test]
fn sequence_embeds_labels_separately_and_keeps_empty_diagram_metrics() {
    let (config, globals, light, _) = setup("classic", Theme::ReduxColor, |_| {});
    let render = |source: &str| {
        let diagram = seq_syntax::parse(source).unwrap();
        let ctx = Context {
            fonts: None,
            diagram: &diagram,
            section: &config.sequence,
            globals: &globals,
            theme: ThemeView {
                light: &light,
                dark: None,
            },
            id: "seq",
        };
        sequence::render_with_tone(&ctx, Tone::Light).unwrap()
    };
    let font_data = |svg: String| {
        svg.split_once("data:font/woff2;base64,")
            .unwrap()
            .1
            .split_once(')')
            .unwrap()
            .0
            .to_owned()
    };
    assert!(!font_data(render("sequenceDiagram\n")).is_empty());
    let labels = |a: &str, b: &str| {
        font_data(render(&format!(
            "sequenceDiagram\n participant {a}\n participant {b}\n"
        )))
    };
    assert_eq!(labels("f", "fi"), labels("fi", "f"));
    assert_ne!(labels("f", "fi"), labels("f", "if"));
}

#[test]
fn sequence_renders_actors_blocks_messages_notes_boxes_and_themes() {
    let src = "\
sequenceDiagram
  title Auth Flow
  accTitle: Sequence Accessible Title
  accDescr: Sequence Accessible Description
  autonumber
  box rgba(220, 235, 255, 0.4) Frontend
    actor User
    participant Api
    participant Web@{ \"type\": \"boundary\" }
  end
  box Backend
    participant Auth@{ \"type\": \"control\" }
    participant DB@{ \"type\": \"database\" }
    participant Cache@{ \"type\": \"collections\" }
    participant Queue@{ \"type\": \"queue\" }
    participant Ent@{ \"type\": \"entity\" }
  end
  link Api: Docs @ https://example.com
  User->>+Api: Start
  Api->>+Web: Login
  Web->>+Auth: Verify
  Auth-->>Auth: Self check
  alt Valid
    Auth-)+DB: Load profile
    DB--)-Auth: Profile
  else Invalid
    Auth-xWeb: 401 Unauthorized
  end
  loop Every 5s
    Web->Cache: Heartbeat
    Cache-->Web: Ack
  end
  opt Audit
    Auth<<->>Queue: Sync
    Queue<<-->>Ent: Flush
  end
  par Notify
    Auth->>Queue: Email
  and Metrics
    Auth->>Cache: Count
  end
  critical Commit
    Auth->>DB: Write
  option Timeout
    Auth--xDB: Rollback
  end
  break Fatal
    Auth->>User: Abort
  end
  rect rgb(245, 245, 220)
    create participant Worker
    Auth->>Worker: Spawn
    note left of Worker: Left note
    note right of Worker: Right note
    note over User,Web: Spanning note
    destroy Worker
    Auth-xWorker: Stop
  end
  Auth-->>-Web: Token
  Web-->>-Api: Session
  Api-->>-User: Welcome
";
    let diag = seq_syntax::parse(src).expect("parse sequence");

    for (label, look, theme, tone, adaptive, mirror) in [
        (
            "seq-no-mirror",
            "classic",
            Theme::ReduxColor,
            Tone::Light,
            false,
            false,
        ),
        (
            "seq-light",
            "classic",
            Theme::ReduxColor,
            Tone::Light,
            false,
            true,
        ),
        (
            "seq-dark",
            "classic",
            Theme::ReduxDarkColor,
            Tone::Dark,
            false,
            true,
        ),
        (
            "seq-adaptive",
            "classic",
            Theme::ReduxColor,
            Tone::Light,
            true,
            true,
        ),
        (
            "seq-neo",
            "neo",
            Theme::ReduxColor,
            Tone::Light,
            false,
            true,
        ),
    ] {
        let (config, globals, light, dark) = setup(look, theme, |val| {
            if let Some(s) = val.get_mut("sequence").and_then(Value::as_object_mut) {
                s.insert("mirrorActors".to_owned(), Value::Bool(mirror));
            }
        });
        let ctx = Context {
            fonts: None,
            diagram: &diag,
            section: &config.sequence,
            globals: &globals,
            theme: ThemeView {
                light: &light,
                dark: adaptive.then_some(&dark),
            },
            id: "seq",
        };
        let svg = sequence::render_with_tone(&ctx, tone).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_valid_svg(&svg, label);
    }
}

#[test]
fn xychart_and_quadrant_render_light_dark_adaptive_and_animated() {
    // XYChart: vertical & horizontal, bar + line, point labels, negative values, and animation.
    let xy_vert = "\
xychart-beta
  title \"Quarterly Revenue\"
  accTitle: XY Title
  accDescr: XY Description
  x-axis \"Quarter\" [Q1, Q2, Q3, Q4]
  y-axis \"USD\" -20 --> 120
  bar \"Actual\" [-10, 45, 80, 110]
  line \"Target\" [10, 50, 75, 100]
";
    let xy_horiz = "\
xychart-beta horizontal
  title \"Horizontal Metrics\"
  x-axis [Alpha, Beta, Gamma]
  y-axis 0 --> 100
  bar \"Score\" [30, 65, 90]
  line \"Avg\" [40, 60, 80]
";
    for (src_label, src) in [("vert", xy_vert), ("horiz", xy_horiz)] {
        let diag = xy_syntax::parse(src).expect("parse xychart");
        for (mode, tone, adaptive, animate) in [
            ("light", Tone::Light, false, false),
            ("dark", Tone::Dark, false, false),
            ("adaptive", Tone::Light, true, false),
            ("animated", Tone::Light, false, true),
        ] {
            let (config, globals, light, dark) = setup("classic", Theme::ReduxColor, |val| {
                if let Some(xy) = val.get_mut("xyChart").and_then(Value::as_object_mut) {
                    xy.insert("showDataLabel".to_owned(), Value::Bool(true));
                }
            });
            let ctx = Context {
                fonts: None,
                diagram: &diag,
                section: &config.xy_chart,
                globals: &globals,
                theme: ThemeView {
                    light: &light,
                    dark: adaptive.then_some(&dark),
                },
                id: "xy",
            };
            let anim = animate.then(Animation::default);
            let svg = xychart::render_with_tone(&ctx, anim, tone)
                .unwrap_or_else(|e| panic!("xy {src_label}-{mode}: {e}"));
            assert_valid_svg(&svg, mode);
        }
    }

    // QuadrantChart: 4 quadrants, classes, close/overlapping points (triggers place_labels).
    let quad_src = "\
quadrantChart
  title Product Priorities
  accTitle: Quadrant Title
  accDescr: Quadrant Description
  x-axis Low Effort --> High Effort
  y-axis Low Impact --> High Impact
  quadrant-1 Strategic
  quadrant-2 Quick Wins
  quadrant-3 Low Priority
  quadrant-4 Fill-Ins
  classDef key color: #d946ef, radius: 8, stroke-color: #333, stroke-width: 2px
  Alpha:::key: [0.20, 0.80]
  Beta: [0.22, 0.79] radius: 7, color: #0ea5e9
  Gamma: [0.85, 0.85]
  Delta: [0.15, 0.15]
  Epsilon: [0.75, 0.25]
  EdgeTop: [0.95, 0.96]
  EdgeBot: [0.04, 0.04]
";
    let qdiag = quad_syntax::parse(quad_src).expect("parse quadrant");
    for (mode, adaptive) in [("quad-light", false), ("quad-adaptive", true)] {
        let (config, globals, light, dark) = setup("classic", Theme::ReduxColor, |_| {});
        let ctx = Context {
            fonts: None,
            diagram: &qdiag,
            section: &config.quadrant_chart,
            globals: &globals,
            theme: ThemeView {
                light: &light,
                dark: adaptive.then_some(&dark),
            },
            id: "quad",
        };
        let svg = quadrant_chart::render(&ctx).unwrap_or_else(|e| panic!("{mode}: {e}"));
        assert_valid_svg(&svg, mode);
    }
}

#[test]
fn empty_donut_keeps_zero_percentages_in_the_numeric_column() {
    let pie = pie_syntax::parse("pie\n  \"Draft\" : 0\n  \"Review\" : 0\n").unwrap();
    let (config, globals, light, _) = setup("classic", Theme::ReduxColor, |_| {});
    let svg = pie::render_with_ring(
        &Context {
            fonts: None,
            diagram: &pie,
            section: &config.pie,
            globals: &globals,
            theme: ThemeView {
                light: &light,
                dark: None,
            },
            id: "empty",
        },
        None,
        true,
    )
    .unwrap();
    assert_eq!(svg.matches(">0%</text>").count(), 2);
    assert!(svg.contains(".legend text[text-anchor=end]{font-variant-numeric:tabular-nums;"));
    assert!(!svg.contains("<path class=\"pieCircle"));
    assert!(!svg.contains(">NaN%"));
}

#[test]
fn adaptive_xy_uses_matching_palette_slots_for_marks_and_legend_keys() {
    use ferrigura_render::style::{series, theme_variables};
    let (mut config, globals, _, _) = setup("classic", Theme::ReduxColor, |_| {});
    config.xy_chart.show_legend = true;
    config.xy_chart.show_data_label = true;
    let light = ThemeTokens::from_value(&theme_variables(Tone::Light));
    let dark = ThemeTokens::from_value(&theme_variables(Tone::Dark));
    for orientation in ["vertical", "horizontal"] {
        let source = format!(
            "xychart {orientation}\n x-axis [a,b]\n y-axis -50 --> 100\n line \"Target\" [40,60]\n bar \"Actual\" [1,90]\n"
        );
        let chart = xy_syntax::parse_prepared_with_config(
            &ferrigura_syntax::preprocess::prepare(&source).unwrap(),
            None,
            Some(&series(Tone::Light).join(",")),
        )
        .unwrap();
        let ctx = Context {
            fonts: None,
            diagram: &chart,
            section: &config.xy_chart,
            globals: &globals,
            theme: ThemeView {
                light: &light,
                dark: Some(&dark),
            },
            id: "series",
        };
        let svg = xychart::render_with_animation(&ctx, Some(Animation::default())).unwrap();
        for index in 0..2 {
            assert!(svg.contains(&format!(
                "light-dark({},{})",
                series(Tone::Light)[index],
                series(Tone::Dark)[index]
            )));
            assert_eq!(svg.matches(&format!("data-series=\"{index}\"")).count(), 1);
        }
        assert!(svg.contains(".legend .markers [data-series='1']"));
        assert!(svg.contains("class=\"series-line\""));
        assert!(svg.contains("class=\"value-inside\""));
        assert!(svg.contains("class=\"value-outside\""));
    }
}

#[test]
fn quadrant_points_with_authored_colors_keep_them_in_both_schemes() {
    use ferrigura_render::style::theme_variables;
    let (config, globals, _, _) = setup("classic", Theme::ReduxColor, |_| {});
    let chart = quad_syntax::parse("quadrantChart\n x-axis Low --> High\n y-axis Low --> High\n A: [0.2, 0.3] color: #0969C3, stroke-color: #222222\n B: [0.8, 0.7]\n").unwrap();
    let svg = quadrant_chart::render(&Context {
        fonts: None,
        diagram: &chart,
        section: &config.quadrant_chart,
        globals: &globals,
        theme: ThemeView {
            light: &ThemeTokens::from_value(&theme_variables(Tone::Light)),
            dark: Some(&ThemeTokens::from_value(&theme_variables(Tone::Dark))),
        },
        id: "quad",
    })
    .unwrap();
    assert_eq!(svg.matches("data-custom-fill=\"\"").count(), 2);
    assert_eq!(svg.matches("data-custom-stroke=\"\"").count(), 1);
    assert!(svg.contains("light-dark(#0969C3,#66B4FF)"));
    assert!(svg.contains("stroke=\"#222222\""));
}
