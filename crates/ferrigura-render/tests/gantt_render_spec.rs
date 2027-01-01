//! The gantt renderer's output: the order of its elements, the widths of the labels, the rows of the
//! compact layout, the today marker and the excluded days, as `ganttRenderer.js` writes them. The
//! snapshots pin the full output of the gantt fixtures; these tests pin its structure.

use ferrigura_model::config::{defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::gantt::{GanttSection, render};
use ferrigura_render::style::Tone;
use ferrigura_syntax::gantt::{Options, parse_with};

/// 2014-01-01T00:00Z, the first day of the diagrams below.
const JAN_1_2014: i64 = 1_388_534_400_000;

/// Renders a diagram with the redux-color theme and the given configuration, at `now`.
fn draw(text: &str, now: i64, gantt: &[(&str, Value)]) -> String {
    let diagram = parse_with(text, Options { now }).expect("the diagram parses");
    let mut value = defaults();
    for (key, setting) in gantt {
        value
            .get_mut("gantt")
            .and_then(Value::as_object_mut)
            .expect("the gantt section")
            .insert((*key).to_owned(), setting.clone());
    }
    let config = typed(&value).expect("the configuration");
    let variables = Theme::ReduxColor.variables(None);
    let tokens = ThemeTokens::from_value(&variables);
    render(&Context {
        fonts: None,
        diagram: &diagram,
        section: &GanttSection {
            config: &config.gantt,
            now,
            tone: Tone::Light,
        },
        globals: &Globals::of(&config),
        theme: ThemeView {
            light: &tokens,
            dark: None,
        },
        id: "chart",
    })
    .expect("the diagram renders")
}

/// The drawn elements of the chart: what follows the style element.
fn body(svg: &str) -> &str {
    let end = svg.find("</style>").expect("a style element") + "</style>".len();
    &svg[end..]
}

#[test]
fn the_empty_group_comes_first_and_the_title_last() {
    let svg = draw(
        "gantt\n  dateFormat YYYY-MM-DD\n  title Plan\n  section A\n  one :a1, 2014-01-01, 1d\n",
        JAN_1_2014,
        &[],
    );
    assert!(body(&svg).starts_with("<g></g><g"), "{svg}");
    assert!(
        body(&svg).contains("<text x=\"10\" y=\"25\" class=\"titleText\""),
        "{svg}"
    );
    assert!(svg.ends_with(">Plan</text></svg>"), "{svg}");
}

#[test]
fn a_label_is_measured_without_the_blanks_at_its_end() {
    // Trailing blanks are not laid out (`width-` in the class matches the trimmed label).
    let padded = draw(
        "gantt\n  dateFormat YYYY-MM-DD\n  section A\n  Completed task            :done, des1, 2014-01-01, 1d\n",
        JAN_1_2014,
        &[],
    );
    let trimmed = draw(
        "gantt\n  dateFormat YYYY-MM-DD\n  section A\n  Completed task :done, des1, 2014-01-01, 1d\n",
        JAN_1_2014,
        &[],
    );
    let width_class = |svg: &str| {
        let start = svg.find("class=\"taskText ").expect("taskText class");
        let end = start + svg[start..].find('"').expect("open") + 1;
        let rest = &svg[end..];
        let close = rest.find('"').expect("close");
        rest[..close].to_owned()
    };
    assert_eq!(width_class(&padded), width_class(&trimmed));
    assert!(
        padded.contains(">Completed task            </text>"),
        "{padded}"
    );
}

#[test]
fn compact_rows_hold_the_tasks_that_overlap_in_separate_rows() {
    // `a1` and `a2` overlap, so the section needs two rows; `a3` fits in the first row again.
    let svg = draw(
        "gantt\n  dateFormat YYYY-MM-DD\n  section S\n  a :a1, 2014-01-01, 3d\n  b :a2, 2014-01-02, 1d\n  c :a3, 2014-01-05, 1d\n",
        JAN_1_2014,
        &[("displayMode", Value::from("compact"))],
    );
    // Two rows of 24 px after the top padding of 50 px, twice: 2 * 50 + 2 * 24 = 148.
    assert!(svg.contains("viewBox=\"0 0 1200 148\""), "{svg}");
}

#[test]
fn the_today_marker_is_at_now() {
    // The domain starts at `now`, so in the lanes layout the marker sits at the left lane boundary
    // (165 px) and runs from the title's margin (25 px) to 25 px above the bottom (136 - 25 = 111).
    let svg = draw(
        "gantt\n  dateFormat YYYY-MM-DD\n  section S\n  a :a1, 2014-01-01, 1d\n",
        JAN_1_2014,
        &[],
    );
    assert!(
        body(&svg).contains(
            "<g class=\"today\"><line x1=\"165\" x2=\"165\" y1=\"25\" y2=\"111\" class=\"today\""
        ),
        "{svg}"
    );
}

#[test]
fn a_run_of_excluded_days_that_ends_the_span_is_not_drawn() {
    // The manual end (Sunday) is not moved past the weekend, so the excluded run of Saturday and
    // Sunday is still open when the span ends. The reference does not push an open run
    // (`ganttRenderer.js:580-590`), so no excluded range is drawn.
    let svg = draw(
        "gantt\n  dateFormat YYYY-MM-DD\n  excludes weekends\n  section S\n  a :a1, 2014-01-02, 2014-01-05\n",
        JAN_1_2014,
        &[],
    );
    assert!(!body(&svg).contains("exclude-range"), "{svg}");
    let excluded_midweek = draw(
        "gantt\n  dateFormat YYYY-MM-DD\n  excludes weekends\n  section S\n  a :a1, 2014-01-02, 2014-01-06\n  b :b1, 2014-01-06, 1d\n",
        JAN_1_2014,
        &[],
    );
    assert_eq!(
        body(&excluded_midweek)
            .matches("class=\"exclude-range\"")
            .count(),
        1,
        "{excluded_midweek}"
    );
}

#[test]
fn a_milestone_label_carries_the_milestone_class() {
    let svg = draw(
        "gantt\n  dateFormat YYYY-MM-DD\n  section S\n  Launch :milestone, m1, 2014-01-02, 0d\n",
        JAN_1_2014,
        &[],
    );
    assert!(
        body(&svg).contains("class=\"taskTextOutsideRight taskTextOutside0  milestoneText"),
        "{svg}"
    );
}

#[test]
fn an_explicit_title_color_reaches_the_title_and_its_style() {
    let diagram = parse_with(
        "gantt\n title Schedule\n dateFormat YYYY-MM-DD\n Review :2014-01-01, 2d\n",
        Options { now: JAN_1_2014 },
    )
    .unwrap();
    let config = typed(&defaults()).unwrap();
    let mut globals = Globals::of(&config);
    globals.title_color_set = true;
    let custom = Value::from(serde_json::json!({"titleColor":"#346789"}));
    let tokens = ThemeTokens::from_value(&Theme::ReduxColor.variables(Some(&custom)));
    let svg = render(&Context {
        fonts: None,
        diagram: &diagram,
        section: &GanttSection {
            config: &config.gantt,
            now: JAN_1_2014,
            tone: Tone::Light,
        },
        globals: &globals,
        theme: ThemeView {
            light: &tokens,
            dark: None,
        },
        id: "custom",
    })
    .unwrap();
    assert!(svg.contains(".titleText{fill:var(--titleColor)"));
    assert!(body(&svg).contains("class=\"titleText\" fill=\"#346789\""));
}

#[test]
fn section_colors_follow_the_default_palette_in_both_tones() {
    use ferrigura_render::style::{series, series_tint, theme_variables};

    let diagram = parse_with(
        "gantt\n dateFormat YYYY-MM-DD\n section Plan\n Draft :2014-01-01, 2d\n section Ship\n Release :active, 2014-01-03, 1d\n",
        Options { now: JAN_1_2014 },
    )
    .unwrap();
    let config = typed(&defaults()).unwrap();
    for tone in [Tone::Light, Tone::Dark] {
        let tokens = ThemeTokens::from_value(&theme_variables(tone));
        let svg = render(&Context {
            fonts: None,
            diagram: &diagram,
            section: &GanttSection {
                config: &config.gantt,
                now: JAN_1_2014,
                tone,
            },
            globals: &Globals::of(&config),
            theme: ThemeView {
                light: &tokens,
                dark: None,
            },
            id: "schedule",
        })
        .unwrap();
        assert!(svg.contains(".active1{fill: var(--seriesTint1); stroke: var(--series1)}"));
        assert!(svg.contains(&format!("--seriesTint1: {};", series_tint(tone)[1])));
        assert!(body(&svg).contains(series(tone)[1]));
    }
}
