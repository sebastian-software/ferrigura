//! Chart labels that Mermaid 13 draws on several lines or with styled runs: pie, gantt, XY chart
//! and quadrant chart, in each layout the chart has. A plain label keeps the chart's own text, so
//! every case compares the rich drawing with the plain one.

use ferrigura_model::config::{MermaidConfig, defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::gantt::GanttSection;
use ferrigura_render::style::Tone;
use ferrigura_render::{gantt, pie, quadrant_chart, xychart};
use ferrigura_syntax::{
    gantt as gantt_syntax, pie as pie_syntax, quadrant_chart as quad_syntax, xychart as xy_syntax,
};

const JAN_1_2014: i64 = 1_388_534_400_000;

fn setup(mutate: impl FnOnce(&mut Value)) -> (MermaidConfig, Globals, ThemeTokens) {
    let mut val = defaults();
    mutate(&mut val);
    let config = typed(&val).expect("valid config");
    let globals = Globals::of(&config);
    let light = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
    (config, globals, light)
}

fn section(val: &mut Value, name: &str, key: &str, value: Value) {
    if let Some(map) = val.get_mut(name).and_then(Value::as_object_mut) {
        map.insert(key.to_owned(), value);
    }
}

fn view_box(svg: &str) -> Vec<f64> {
    let at = svg.find("viewBox=\"").expect("a view box") + 9;
    let end = at + svg[at..].find('"').unwrap();
    svg[at..end]
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect()
}

fn tspans(svg: &str) -> usize {
    svg.matches("<tspan").count()
}

fn pie_svg(src: &str, ring: bool, mutate: impl FnOnce(&mut Value)) -> String {
    let diagram = pie_syntax::parse(src).expect("parse pie");
    let (config, globals, light) = setup(mutate);
    let ctx = Context {
        fonts: None,
        diagram: &diagram,
        section: &config.pie,
        globals: &globals,
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        id: "pie",
    };
    pie::render_with_ring(&ctx, None, ring).expect("render pie")
}

#[test]
fn pie_titles_and_legend_rows_of_several_lines_grow_the_chart() {
    let plain = "pie showData\n title Shares\n \"Alpha\" : 40\n \"Beta\" : 60\n";
    let rich = "pie showData\n title Shares<br><b>2024</b>\n \"Alpha<br><i>first</i>\" : 40\n \"`**Beta**`\" : 60\n";
    for ring in [false, true] {
        for position in ["right", "left", "top", "bottom", "center"] {
            let draw = |src| {
                pie_svg(src, ring, |val| {
                    section(val, "pie", "legendPosition", Value::String(position.into()));
                })
            };
            let (before, after) = (draw(plain), draw(rich));
            assert!(after.contains(">2024<"), "{ring} {position}");
            assert!(after.contains(">first<"), "{ring} {position}");
            assert!(!after.contains("**Beta**"), "{ring} {position}");
            assert!(tspans(&after) > tspans(&before), "{ring} {position}");
            let (b, a) = (view_box(&before), view_box(&after));
            assert!(a[3] > b[3] || a[2] > b[2], "{ring} {position}: {b:?} {a:?}");
        }
    }
    // A classic pie's title grows upward.
    let classic = pie_svg(rich, false, |val| {
        section(val, "pie", "textPosition", Value::Number(0.75));
    });
    assert!(view_box(&classic)[1] < 0.0);
}

fn gantt_svg(src: &str, compact: bool, markdown: bool) -> String {
    let diagram = gantt_syntax::parse_with(src, gantt_syntax::Options { now: JAN_1_2014 })
        .expect("parse gantt");
    let (config, mut globals, light) = setup(|val| {
        if compact {
            section(val, "gantt", "displayMode", Value::String("compact".into()));
        }
    });
    if markdown {
        globals.markdown_always_on = Some(true);
    }
    let gantt_section = GanttSection {
        config: &config.gantt,
        now: JAN_1_2014,
        tone: Tone::Light,
    };
    let ctx = Context {
        fonts: None,
        diagram: &diagram,
        section: &gantt_section,
        globals: &globals,
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        id: "gantt",
    };
    gantt::render(&ctx).expect("render gantt")
}

#[test]
fn gantt_titles_sections_and_tasks_of_several_lines() {
    let src = "gantt
 dateFormat YYYY-MM-DD
 title Plan<br><b>2014</b>
 section Build<br><u>core</u>
 Inside <b>bar</b><br>two :a, 2014-01-01, 20d
 A long label that ends outside<br>of its <i>bar</i> :b, 2014-01-21, 1d
 Ship<br>it :milestone, m, 2014-01-10, 0d
 section Plain
 Open <b>me</b><br>now :t3, 2014-01-02, 2d
 click t3 href \"https://example.com\"
 Freeze<br>here :vert, v, 2014-01-08, 0d
";
    let plain = "gantt
 dateFormat YYYY-MM-DD
 title Plan
 section Build
 Inside :a, 2014-01-01, 20d
";
    for compact in [false, true] {
        let (before, after) = (
            gantt_svg(plain, compact, false),
            gantt_svg(src, compact, false),
        );
        for word in [">2014<", ">core<", " bar<", ">two<", ">it<", ">now<"] {
            assert!(after.contains(word), "{compact}: {word}");
        }
        assert!(view_box(&after)[1] < view_box(&before)[1], "{compact}");
    }
    let markdown = gantt_svg(
        "gantt\n dateFormat YYYY-MM-DD\n title **Plan**\n section *Build*\n **Task** :a, 2014-01-01, 2d\n",
        false,
        true,
    );
    assert!(!markdown.contains("**"), "{markdown}");
    assert!(markdown.contains(">Plan<"));
}

fn xy_svg(src: &str, markdown: bool) -> String {
    let diagram = xy_syntax::parse(src).expect("parse xychart");
    let (config, mut globals, light) = setup(|val| {
        section(val, "xyChart", "showLegend", Value::Bool(true));
    });
    if markdown {
        globals.markdown_always_on = Some(true);
    }
    let ctx = Context {
        fonts: None,
        diagram: &diagram,
        section: &config.xy_chart,
        globals: &globals,
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        id: "xy",
    };
    xychart::render_with_tone(&ctx, None, Tone::Light).expect("render xychart")
}

#[test]
fn xy_chart_titles_axes_categories_and_legends_of_several_lines() {
    for orientation in ["", " horizontal"] {
        let rich = format!(
            "xychart{orientation}
 title \"Revenue<br><b>2014</b>\"
 x-axis \"`**Quarter**`\" [\"Q1<br>early\", Q2, 3]
 y-axis \"USD<br>k\" 0 --> 100
 bar \"Actual<br><i>booked</i>\" [10, 50, 80]
 line \"Plan\" [20, 40, 90]
"
        );
        let plain = format!(
            "xychart{orientation}
 title \"Revenue\"
 x-axis \"Quarter\" [Q1, Q2, 3]
 y-axis \"USD\" 0 --> 100
 bar \"Actual\" [10, 50, 80]
 line \"Plan\" [20, 40, 90]
"
        );
        let (before, after) = (xy_svg(&plain, false), xy_svg(&rich, false));
        for word in [">2014<", ">early<", ">booked<", ">k<", ">Quarter<"] {
            assert!(after.contains(word), "{orientation}: {word}");
        }
        assert!(!after.contains("**Quarter**"), "{orientation}");
        assert!(tspans(&after) > tspans(&before), "{orientation}");
    }
    let markdown = xy_svg(
        "xychart\n title \"**Revenue**\"\n x-axis [a, b]\n bar \"*Actual*\" [1, 2]\n",
        true,
    );
    assert!(markdown.contains(">Revenue<"), "{markdown}");
    assert!(markdown.contains(">Actual<"), "{markdown}");
}

fn quadrant_svg(src: &str, mutate: impl FnOnce(&mut Value)) -> String {
    let diagram = quad_syntax::parse(src).expect("parse quadrant");
    let (config, globals, light) = setup(mutate);
    let ctx = Context {
        fonts: None,
        diagram: &diagram,
        section: &config.quadrant_chart,
        globals: &globals,
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        id: "quad",
    };
    quadrant_chart::render(&ctx).expect("render quadrant")
}

#[test]
fn quadrant_texts_of_several_lines_grow_away_from_the_square() {
    let texts = "quadrantChart
 title \"Priorities<br><b>2014</b>\"
 x-axis \"Low<br>effort\" --> \"High<br><i>effort</i>\"
 y-axis \"Low<br>impact\" --> \"High<br>impact\"
 quadrant-1 \"`**Do** first`\"
 quadrant-2 \"Plan<br>it\"
 quadrant-3 \"Drop<br>it\"
 quadrant-4 \"Hand<br>off\"
";
    let plain = "quadrantChart
 title Priorities
 x-axis Low --> High
 y-axis Low --> High
 quadrant-1 Do
";
    let with_points = format!("{texts} \"A<br><b>one</b>\": [0.3, 0.6]\n B: [0.31, 0.61]\n");
    let plain_points = format!("{plain} A: [0.3, 0.6]\n");
    for (rich, base) in [(texts.to_owned(), plain), (with_points, &plain_points[..])] {
        for (x, y) in [("top", "left"), ("bottom", "right")] {
            let draw = |src: &str| {
                quadrant_svg(src, |val| {
                    section(
                        val,
                        "quadrantChart",
                        "xAxisPosition",
                        Value::String(x.into()),
                    );
                    section(
                        val,
                        "quadrantChart",
                        "yAxisPosition",
                        Value::String(y.into()),
                    );
                })
            };
            let (before, after) = (draw(base), draw(&rich));
            for word in [">2014<", ">effort<", ">impact<", ">Do<", ">off<"] {
                assert!(after.contains(word), "{x} {y}: {word}");
            }
            assert!(!after.contains("**Do**"), "{x} {y}");
            let (b, a) = (view_box(&before), view_box(&after));
            assert!(
                a[0] < b[0] || a[1] < b[1] || a[2] > b[2] || a[3] > b[3],
                "{x} {y}"
            );
        }
    }
}
