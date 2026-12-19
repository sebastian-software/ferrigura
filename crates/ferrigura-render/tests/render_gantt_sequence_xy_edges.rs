//! Integration tests for gantt lanes/ticks/weekdays/ID remapping, sequence destroy & central
//! connections, xychart point labels & data labels, and pie edge cases.

use ferrigura_model::config::{defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_model::xychart::Plot;
use ferrigura_render::animation::{Animation, AnimationOrder};
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::design::Tone;
use ferrigura_render::gantt::{self, GanttSection};
use ferrigura_render::{pie, sequence, xychart};
use ferrigura_syntax::{
    gantt as gantt_syntax, pie::parse as parse_pie, sequence::parse as parse_sequence,
    xychart::parse as parse_xychart,
};

const MAR_1_2024: i64 = 1_709_251_200_000;

fn setup(
    mutate: impl FnOnce(&mut Value),
) -> (
    ferrigura_model::config::MermaidConfig,
    Globals,
    ThemeTokens,
    ThemeTokens,
) {
    let mut val = defaults();
    mutate(&mut val);
    let config = typed(&val).expect("valid config");
    let globals = Globals::of(&config);
    let light = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
    let dark = ThemeTokens::from_value(&Theme::ReduxDarkColor.variables(None));
    (config, globals, light, dark)
}

#[test]
fn gantt_lanes_ticks_weekdays_ids_and_errors() {
    let opts = gantt_syntax::Options { now: MAR_1_2024 };

    let mut src_anim = Animation::default();
    src_anim.order = AnimationOrder::Source;

    // 1. Non-compact, non-vert gantt in design mode activates `lanes = true`.
    for (title, end_date, axis_fmt, tone, anim) in [
        (
            "Sprint Plan",
            "2024-03-18",
            "%b %d",
            Tone::Light,
            Some(src_anim),
        ),
        ("", "2024-05-15", "%b %d", Tone::Dark, None),
        ("Quarterly", "2024-06-01", "%Y-%m-%d", Tone::Light, None),
    ] {
        let src = format!(
            "gantt\n\
             dateFormat YYYY-MM-DD\n\
             axisFormat {axis_fmt}\n\
             {title_line}\
             section Build<br/>Phase\n\
             Done task :done, t1, 2024-03-01, 2024-03-05\n\
             Active task :active, t2, after t1, 5d\n\
             Critical task :crit, t3, after t2, {end_date}\n\
             Ship milestone :milestone, m1, {end_date}, 0d\n",
            title_line = if title.is_empty() {
                String::new()
            } else {
                format!("title {title}\n")
            }
        );
        let diagram = gantt_syntax::parse_with(&src, opts).expect("parse gantt lanes");
        let (config, globals, light, dark) = setup(|_| {});
        let section = GanttSection {
            config: &config.gantt,
            now: MAR_1_2024 + 3 * 86_400_000,
            design: Some(tone),
        };
        let ctx = Context {
            fonts: None,
            diagram: &diagram,
            id: "gantt-lanes",
            theme: ThemeView {
                light: &light,
                dark: Some(&dark),
            },
            globals: &globals,
            section: &section,
        };
        let svg = gantt::render_with_animation(&ctx, anim).expect("render gantt lanes");
        assert!(svg.contains("calendar"));
    }

    // 2. All tickInterval units, topAxis, dateFormat D, and all 7 weekdays + invalid weekday error.
    let units = [
        (
            "YYYY-MM-DD HH:mm:ss.SSS",
            "2024-03-01 00:00:00.000",
            "2024-03-01 00:00:00.500",
            "100millisecond",
        ),
        (
            "YYYY-MM-DD HH:mm:ss",
            "2024-03-01 00:00:00",
            "2024-03-01 00:01:00",
            "15second",
        ),
        (
            "YYYY-MM-DD HH:mm",
            "2024-03-01 00:00",
            "2024-03-01 00:30",
            "10minute",
        ),
        (
            "YYYY-MM-DD HH:mm",
            "2024-03-01 00:00",
            "2024-03-01 12:00",
            "4hour",
        ),
        ("YYYY-MM-DD", "2024-03-01", "2024-03-10", "2day"),
        ("YYYY-MM-DD", "2024-01-01", "2024-06-01", "1month"),
    ];
    let (config, globals, light, _) = setup(|_| {});
    let section = GanttSection {
        config: &config.gantt,
        now: MAR_1_2024,
        design: None,
    };
    for (df, s, e, interval) in units {
        let src = format!(
            "gantt\n\
             dateFormat {df}\n\
             tickInterval {interval}\n\
             topAxis\n\
             section S\n\
             Task :t1, {s}, {e}\n"
        );
        let diag = gantt_syntax::parse_with(&src, opts).expect("parse unit gantt");
        let ctx = Context {
            fonts: None,
            diagram: &diag,
            id: "g-unit",
            theme: ThemeView {
                light: &light,
                dark: None,
            },
            globals: &globals,
            section: &section,
        };
        let svg = gantt::render(&ctx).expect("render unit gantt");
        assert!(svg.starts_with("<svg"));
    }

    for day in [
        "sunday",
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
    ] {
        let src = format!(
            "gantt\n\
             dateFormat YYYY-MM-DD\n\
             tickInterval 1week\n\
             weekday {day}\n\
             section S\n\
             Task :t1, 2024-03-01, 2024-04-01\n"
        );
        let diag = gantt_syntax::parse_with(&src, opts).expect("parse weekday gantt");
        let ctx = Context {
            fonts: None,
            diagram: &diag,
            id: "g-wk",
            theme: ThemeView {
                light: &light,
                dark: None,
            },
            globals: &globals,
            section: &section,
        };
        assert!(gantt::render(&ctx).is_ok());
    }

    // Invalid weekday errors cleanly when week ticks are requested.
    let mut bad_wk = gantt_syntax::parse_with(
        "gantt\ndateFormat YYYY-MM-DD\ntickInterval 1week\nsection S\nT :t1, 2024-03-01, 2024-04-01\n",
        opts,
    )
    .expect("parse");
    bad_wk.weekday = "funday".to_owned();
    let (bad_cfg, bad_globals, _, _) = setup(|_| {});
    let bad_section = GanttSection {
        config: &bad_cfg.gantt,
        now: MAR_1_2024,
        design: None,
    };
    let bad_ctx = Context {
        fonts: None,
        diagram: &bad_wk,
        id: "g-bad",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &bad_globals,
        section: &bad_section,
    };
    assert!(gantt::render(&bad_ctx).is_err());

    // Excessive ticks (> MAX_TICK_COUNT) + > 5-year excludes early exit + dateFormat D.
    let long_src = "\
gantt
    dateFormat YYYY-MM-DD
    excludes weekends
    tickInterval 1millisecond
    section Long
    Span :t1, 2020-01-01, 2027-01-01
";
    let long_diag = gantt_syntax::parse_with(long_src, opts).expect("parse long gantt");
    let long_ctx = Context {
        fonts: None,
        diagram: &long_diag,
        id: "g-long",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &section,
    };
    assert!(gantt::render(&long_ctx).is_ok());

    let day_fmt = gantt_syntax::parse_with("gantt\ndateFormat D\nsection S\nA :a1, 1, 5d\n", opts)
        .expect("parse D");
    let day_ctx = Context {
        fonts: None,
        diagram: &day_fmt,
        id: "g-d",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &section,
    };
    assert!(gantt::render(&day_ctx).is_ok());

    // All strftime directives in gantt/format.rs (including pad flags `-`, `_`, `0`, and unknown `%?`).
    let fmt_src = "\
gantt
    dateFormat YYYY-MM-DD HH:mm:ss
    axisFormat %a %A %b %B %c %d %e %f %g %G %H %I %j %L %m %M %p %q %Q %s %S %u %U %V %w %W %x %X %y %Y %Z %% %-d %_d %0d %?
    section Fmt
    Task :f1, 2024-03-01 09:05:03, 2024-03-03 18:30:45
";
    let fmt_diag = gantt_syntax::parse_with(fmt_src, opts).expect("parse format directives");
    let fmt_ctx = Context {
        fonts: None,
        diagram: &fmt_diag,
        id: "g-fmt",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &section,
    };
    assert!(gantt::render(&fmt_ctx).is_ok());

    // 3. ResolvedGanttIds & fragment link remapping.
    let id_src = "\
gantt
    accTitle: Gantt Title
    accDescr: Gantt Desc
    dateFormat YYYY-MM-DD
    section Links
    Entity Task :a#45;b, 2024-03-01, 2d
    Literal Task :a-b, 2024-03-02, 2d
    Dup One :dup, 2024-03-03, 2d
    Dup Two :dup, 2024-03-04, 2d
    Encoded :g%41, 2024-03-05, 2d
    Double :g%2541, 2024-03-06, 2d
    click a#45;b href \"#g-id-a#45;b\"
    click a-b href \"#g-id-a%2Db\"
    click dup href \"#g-id-g%41\"
    click g%41 href \"#35;g-id-dup-text\"
";
    let id_diag = gantt_syntax::parse_with(id_src, opts).expect("parse gantt ids");
    for svg_id in ["g-id", "g\tid\nws"] {
        let ctx = Context {
            fonts: None,
            diagram: &id_diag,
            id: svg_id,
            theme: ThemeView {
                light: &light,
                dark: None,
            },
            globals: &globals,
            section: &section,
        };
        let svg = gantt::render(&ctx).expect("render gantt ids");
        assert!(svg.starts_with("<svg"));
    }
}

#[test]
fn sequence_destroy_sender_receiver_and_central_connections() {
    let source = "\
sequenceDiagram
    autonumber
    participant Alice
    actor Bob
    participant Carol
    actor Dave

    Alice()->>Bob: reverse L to R
    Bob->>()Alice: central R to L
    Alice()->>()Bob: dual solid L to R
    Bob()->>()Alice: dual solid R to L
    Alice()-->>Bob: dotted reverse L to R
    Bob-->>()Alice: dotted central R to L
    Alice()-->>()Carol: dual dotted L to R
    Carol<<->>()Alice: bidirectional central R to L
    Alice()<<-->>Carol: bidirectional reverse L to R

    destroy Alice
    Alice->>Bob: sender participant destroyed L to R
    destroy Bob
    Bob->>Carol: sender glyph actor destroyed L to R
    destroy Carol
    Carol->>Dave: receiver check
    destroy Dave
    Carol->>Dave: receiver glyph actor destroyed
";
    let diagram = parse_sequence(source).expect("parse sequence central+destroy");

    for (mirror, design, adaptive) in [
        (true, None, false),
        (false, None, false),
        (true, Some(Tone::Light), false),
        (true, Some(Tone::Dark), true),
    ] {
        let (config, globals, light, dark) = setup(|val| {
            if let Some(s) = val.get_mut("sequence").and_then(Value::as_object_mut) {
                s.insert("mirrorActors".to_owned(), Value::Bool(mirror));
            }
        });
        let ctx = Context {
            fonts: None,
            diagram: &diagram,
            id: "seq-central",
            theme: ThemeView {
                light: &light,
                dark: adaptive.then_some(&dark),
            },
            globals: &globals,
            section: &config.sequence,
        };
        let svg =
            sequence::render_with_design(&ctx, design).expect("render sequence central+destroy");
        assert!(svg.contains("centralConnection") || svg.contains("<circle"));
    }

    // Reverse direction (R -> L) destroy of both sender and receiver (participant + actor).
    let rev_src = "\
sequenceDiagram
    participant Left
    actor Mid
    participant Right
    destroy Right
    Right->>Left: R to L sender participant destroy
    destroy Mid
    Mid->>Left: R to L sender glyph destroy
";
    let rev_diag = parse_sequence(rev_src).expect("parse rev destroy");
    let (config, globals, light, _) = setup(|_| {});
    let ctx = Context {
        fonts: None,
        diagram: &rev_diag,
        id: "seq-rev",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &config.sequence,
    };
    assert!(sequence::render(&ctx).is_ok());
}

#[test]
fn xychart_point_labels_data_labels_and_pie_edges() {
    // 1. XYChart with showDataLabel = true AND explicit line point_labels in both vertical & horizontal,
    // classic, design light/dark, and animated.
    for orientation in ["", "horizontal"] {
        let src = format!(
            "xychart-beta {orientation}\n\
             title \"Quarterly Revenue\"\n\
             x-axis \"Quarter\" [Q1, Q2, Q3, Q4]\n\
             y-axis \"USD\" -20 --> 120\n\
             bar \"Bars\" [-10, 45, 80, 110]\n\
             line \"Trend\" [10, 55, 75, 100]\n"
        );
        let mut diag = parse_xychart(&src).expect("parse xychart");
        for plot in &mut diag.plots {
            if let Plot::Line { point_labels, .. } = plot {
                *point_labels = Some(vec![
                    "10k".to_owned(),
                    String::new(),
                    "75k".to_owned(),
                    "100k".to_owned(),
                ]);
            }
        }
        let (config, globals, light, dark) = setup(|val| {
            if let Some(xy) = val.get_mut("xyChart").and_then(Value::as_object_mut) {
                xy.insert("showDataLabel".to_owned(), Value::Bool(true));
            }
        });
        let mut xy_src_anim = Animation::default();
        xy_src_anim.order = AnimationOrder::Source;
        let mut xy_flow_anim = Animation::default();
        xy_flow_anim.order = AnimationOrder::Flow;
        for (design, anim, adaptive) in [
            (None, None, false),
            (Some(Tone::Light), Some(xy_src_anim), false),
            (Some(Tone::Dark), Some(xy_flow_anim), true),
        ] {
            let ctx = Context {
                fonts: None,
                diagram: &diag,
                id: "xy-labels",
                theme: ThemeView {
                    light: &light,
                    dark: adaptive.then_some(&dark),
                },
                globals: &globals,
                section: &config.xy_chart,
            };
            let svg =
                xychart::render_with_design(&ctx, anim, design).expect("render xychart labels");
            assert!(svg.contains("Quarterly Revenue"));
        }
    }

    // Line-only xychart with default showDataLabel = false (and no manual point_labels) in design
    // mode exercises automatic point-value labels in both vertical and horizontal layouts.
    for orientation in ["", "horizontal"] {
        let line_src = format!(
            "xychart-beta {orientation}\n\
             title \"Line Values\"\n\
             x-axis [A, B, C, D]\n\
             y-axis 0 --> 100\n\
             line [20, 50, 70, 90]\n"
        );
        let line_diag = parse_xychart(&line_src).expect("parse line-only xychart");
        let (config, globals, light, _) = setup(|_| {});
        let ctx = Context {
            fonts: None,
            diagram: &line_diag,
            id: "xy-line-vals",
            theme: ThemeView {
                light: &light,
                dark: None,
            },
            globals: &globals,
            section: &config.xy_chart,
        };
        let svg = xychart::render_with_design(&ctx, None, Some(Tone::Light))
            .expect("render line-only design");
        assert!(svg.contains("point-value"));
    }

    // Numeric linear x-axis with negative bar range.
    let num_src = "\
xychart-beta
    x-axis 0 --> 10
    y-axis -50 --> 0
    bar [-40, -20, -10]
    line [-35, -15, -5]
";
    let num_diag = parse_xychart(num_src).expect("parse numeric xychart");
    let (config, globals, light, _) = setup(|val| {
        if let Some(xy) = val.get_mut("xyChart").and_then(Value::as_object_mut) {
            xy.insert("showDataLabel".to_owned(), Value::Bool(true));
        }
    });
    let ctx = Context {
        fonts: None,
        diagram: &num_diag,
        id: "xy-num",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &config.xy_chart,
    };
    assert!(xychart::render_with_design(&ctx, None, Some(Tone::Light)).is_ok());

    // 2. Pie edge cases: showData, custom textPosition, useMaxWidth = false, adaptive dark.
    let pie_diag =
        parse_pie("pie showData\n    title Breakdown\n    \"Alpha\" : 60\n    \"Beta\" : 40\n")
            .expect("parse pie");
    let (config, globals, light, dark) = setup(|val| {
        if let Some(p) = val.get_mut("pie").and_then(Value::as_object_mut) {
            p.insert("textPosition".to_owned(), Value::Number(0.6));
            p.insert("useMaxWidth".to_owned(), Value::Bool(false));
        }
    });
    for design in [false, true] {
        let ctx = Context {
            fonts: None,
            diagram: &pie_diag,
            id: "pie-edge",
            theme: ThemeView {
                light: &light,
                dark: Some(&dark),
            },
            globals: &globals,
            section: &config.pie,
        };
        let svg = pie::render_with_design(&ctx, None, design).expect("render pie edge");
        assert!(svg.contains("Breakdown"));
    }
}
