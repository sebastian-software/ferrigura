//! The xychart renderer's output for the reference's quirks (`docs/diagrams/xychart.md`): the
//! bar labels from their own plot, the color of the data labels, the misspelled class of the left axis
//! line, the bars without a value or below the axis, a plot before a band axis, and the measurement
//! on the screen. The snapshots pin the full output of the xychart fixtures; these tests pin its
//! structure.

use ferrigura_model::config::{defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::RenderError;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::xychart::render;
use ferrigura_syntax::xychart::parse;

/// Renders a chart with the given `xyChart` settings and the redux-color theme (or dark).
fn draw_with(text: &str, xy_chart: &[(&str, Value)], dark: bool) -> Result<String, RenderError> {
    let diagram = parse(text).expect("the diagram parses");
    let mut value = defaults();
    for (key, setting) in xy_chart {
        value
            .get_mut("xyChart")
            .and_then(Value::as_object_mut)
            .expect("the xyChart section")
            .insert((*key).to_owned(), setting.clone());
    }
    let config = typed(&value).expect("the configuration");
    let variables = if dark {
        Theme::ReduxDarkColor.variables(None)
    } else {
        Theme::ReduxColor.variables(None)
    };
    let tokens = ThemeTokens::from_value(&variables);
    let globals = Globals::of(&config);
    render(&Context {
        fonts: None,
        diagram: &diagram,
        section: &config.xy_chart,
        globals: &globals,
        theme: ThemeView {
            light: &tokens,
            dark: None,
        },
        id: "chart",
    })
}

fn draw(text: &str) -> String {
    draw_with(text, &[], false).expect("the diagram renders")
}

fn labels_on() -> Vec<(&'static str, Value)> {
    vec![("showDataLabel", Value::from(serde_json::json!(true)))]
}

/// The elements of the given tag that carry the given attribute text, as their markup. A `text`
/// ends at its closing tag; the other elements here are written with `/>`.
fn elements<'a>(svg: &'a str, tag: &str, needle: &str) -> Vec<&'a str> {
    let open = format!("<{tag} ");
    svg.match_indices(&open)
        .map(|(start, _)| {
            let end = if tag == "text" {
                let close = format!("</{tag}>");
                start + svg[start..].find(&close).expect("the text ends") + close.len()
            } else {
                start + svg[start..].find("/>").expect("the element ends") + 2
            };
            &svg[start..end]
        })
        .filter(|element| element.contains(needle))
        .collect()
}

/// The first path of the group of the given class (`line-plot-0`, for the line of the first plot).
fn first_path_of_group<'a>(svg: &'a str, class: &str) -> &'a str {
    let group = svg
        .split(&format!("<g class=\"{class}\">"))
        .nth(1)
        .expect("the group");
    let start = group.find("<path ").expect("a path");
    let end = start + group[start..].find("/>").expect("the path ends") + 2;
    &group[start..end]
}

/// The x coordinates of the first subpath of a path's `d`, as the numbers written after `M` and `L`.
fn path_xs(d: &str) -> Vec<f64> {
    d.split(['M', 'L'])
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.split(',').next()?.trim().parse::<f64>().ok())
        .collect()
}

#[test]
fn the_bar_labels_take_their_numbers_from_their_own_plot() {
    let svg = draw_with(
        "xychart\n  line [1, 2]\n  bar [100, 200]\n",
        &labels_on(),
        false,
    )
    .expect("the diagram renders");
    let labels = elements(&svg, "text", "dominant-baseline=\"hanging\"");
    assert_eq!(labels.len(), 2, "{svg}");
    assert!(labels[0].contains(">100</text>"), "{svg}");
    assert!(labels[1].contains(">200</text>"), "{svg}");
}

#[test]
fn a_shorter_line_does_not_truncate_bar_labels() {
    let svg = draw_with("xychart\n  line [1]\n  bar [5, 6]\n", &labels_on(), false).unwrap();
    let labels = elements(&svg, "text", "dominant-baseline=\"hanging\"");
    assert_eq!(labels.len(), 2);
    assert!(labels[1].contains(">6</text>"));
}

#[test]
fn the_bar_data_labels_are_white_in_both_themes() {
    for dark in [false, true] {
        let svg = draw_with("xychart\n  line [1, 2]\n  bar [3, 4]\n", &labels_on(), dark)
            .expect("the diagram renders");
        assert!(svg.contains("fill=\"#FFFFFF\""), "dark: {dark}\n{svg}");
    }
}

#[test]
fn the_left_axis_line_has_the_misspelled_class() {
    let svg = draw("xychart\n  line [1, 2]\n");
    assert!(svg.contains("<g class=\"axisl-line\">"), "{svg}");
    assert!(
        svg.contains("<g class=\"axis-line\">") || !svg.contains("bottom-axis"),
        "{svg}"
    );
}

#[test]
fn a_bar_without_a_value_has_no_y_and_a_nan_height() {
    // The second category has no value: the bar is written with no `y` and `height="NaN"`.
    let svg = draw("xychart\n  x-axis [a, b, c]\n  bar [1, 2]\n");
    let bars = elements(&svg, "rect", "height=\"NaN\"");
    assert_eq!(bars.len(), 1, "{svg}");
    assert!(!bars[0].contains(" y=\""), "{}", bars[0]);
}

#[test]
fn a_horizontal_bar_below_the_axis_minimum_has_a_negative_width() {
    let svg = draw("xychart horizontal\n  y-axis 0 --> 10\n  bar [-5, 3]\n");
    // The value left of an axis that starts at zero keeps the reference's rectangle, which no
    // viewer draws; the bar of 3 is a path.
    let bars = elements(&svg, "rect", "stroke-width=\"0\"");
    assert_eq!(bars.len(), 1, "{}", bars.len());
    assert!(bars[0].contains("width=\"-"), "{}", bars[0]);
    assert_eq!(elements(&svg, "path", "stroke-width=\"0\"").len(), 1);
}

#[test]
fn a_plot_before_a_band_axis_collapses_onto_its_first_category() {
    // The line's x values are linear positions, which the band axis does not know: all of them sit
    // at the start of the range.
    let svg = draw("xychart\n  line [1, 2, 3]\n  x-axis [a, b, c]\n");
    let path = first_path_of_group(&svg, "line-plot-0");
    let d = path
        .split("d=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("a path");
    let xs = path_xs(d);
    assert_eq!(xs.len(), 3, "{d}");
    assert!(xs.windows(2).all(|pair| pair[0] == pair[1]), "{d}");
}

#[test]
fn duplicate_categories_both_sit_at_the_first_place() {
    let svg = draw("xychart\n  x-axis [a, a, b]\n  bar [1, 2, 3]\n");
    // A bar is a path that starts at the left of its base.
    let bars = elements(&svg, "path", "stroke-width=\"0\"");
    assert_eq!(bars.len(), 3, "{svg}");
    let x = |bar: &str| {
        bar.split("d=\"M")
            .nth(1)
            .and_then(|rest| rest.split(',').next())
            .expect("an x")
            .to_owned()
    };
    assert_eq!(x(bars[0]), x(bars[1]), "{svg}");
    assert_ne!(x(bars[0]), x(bars[2]), "{svg}");
}

#[test]
fn a_legend_marker_carries_no_data_label() {
    // The reference's `rect` case labels every rectangle of a shape, legend markers included. A
    // marker has no value, so the default labels the bars alone.
    let svg = draw_with(
        "xychart\n  bar \"Sales\" [1, 2]\n  line \"Cost\" [3, 4]\n",
        &labels_on(),
        false,
    )
    .expect("the diagram renders");
    assert!(svg.contains("<g class=\"markers\">"), "{svg}");
    let markers = svg
        .split("<g class=\"markers\">")
        .nth(1)
        .and_then(|rest| rest.split("</g>").next())
        .expect("the markers");
    assert!(!markers.contains("dominant-baseline"), "{svg}");
}

/// The y coordinates a bar's path names, in the order written.
fn bar_ys(bar: &str) -> Vec<f64> {
    let d = bar
        .split("d=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("a path");
    let first = d
        .trim_start_matches('M')
        .split(['V', 'H'])
        .next()
        .and_then(|point| point.split(',').nth(1))
        .and_then(|y| y.parse().ok())
        .expect("the start of the path");
    let mut ys = vec![first];
    ys.extend(
        d.split('V')
            .skip(1)
            .filter_map(|part| part.split(['A', 'Z', 'H']).next()?.parse::<f64>().ok()),
    );
    ys
}

#[test]
fn a_bar_starts_at_zero_and_a_negative_value_hangs_below_it() {
    let svg = draw("xychart\n  x-axis [a, b]\n  y-axis -10 --> 10\n  bar [-5, 5]\n");
    let bars = elements(&svg, "path", "stroke-width=\"0\"");
    assert_eq!(bars.len(), 2, "{svg}");
    let (down, up) = (bar_ys(bars[0]), bar_ys(bars[1]));
    // Both bars start on one line, the one through zero, which the chart draws.
    assert_eq!(down[0], up[0], "{svg}");
    assert!(down[1] > down[0], "the negative bar reaches down: {down:?}");
    assert!(up[1] < up[0], "the positive bar reaches up: {up:?}");
    let baseline = elements(&svg, "line", "class=\"chart-baseline\"");
    assert_eq!(baseline.len(), 1, "{svg}");
    assert!(
        baseline[0].contains(&format!("y1=\"{}\"", up[0])),
        "{}",
        baseline[0]
    );
}

#[test]
fn a_bar_is_as_long_as_its_value() {
    // From zero, the bar of 4 is twice as long as the bar of 2.
    let svg = draw("xychart\n  x-axis [a, b]\n  y-axis 0 --> 4\n  bar [2, 4]\n");
    let bars = elements(&svg, "path", "stroke-width=\"0\"");
    let length = |bar: &str| {
        let ys = bar_ys(bar);
        let top = ys.iter().copied().fold(f64::INFINITY, f64::min);
        // The path leaves out the corner: its radius is the step from the first turn to the top.
        ys[0] - top
    };
    let (two, four) = (length(bars[0]), length(bars[1]));
    assert!((four - 2.0 * two).abs() < 8.0, "{two} {four}");
    assert!(!svg.contains("chart-baseline"), "{svg}");
}

#[test]
fn a_data_label_is_no_larger_than_a_point_value_and_leaves_a_short_bar() {
    let svg = draw_with(
        "xychart\n  x-axis [a, b]\n  y-axis 0 --> 100\n  bar [1, 90]\n",
        &labels_on(),
        false,
    )
    .expect("the diagram renders");
    let labels = elements(&svg, "text", "text-anchor=\"middle\" dominant-baseline=");
    let of = |text: &str| {
        *labels
            .iter()
            .find(|label| label.contains(&format!(">{text}</text>")))
            .unwrap_or_else(|| panic!("the label {text}: {svg}"))
    };
    // The wide bars would hold display type: the label stays at the size of a point value.
    assert!(of("90").contains("font-size=\"16px\""), "{}", of("90"));
    // The bar of 1 is too short for its label, which stands above it on the background.
    assert!(
        of("1").contains("dominant-baseline=\"auto\""),
        "{}",
        of("1")
    );
    assert!(!of("1").contains("fill=\"#FFFFFF\""), "{}", of("1"));
    assert!(of("90").contains("fill=\"#FFFFFF\""), "{}", of("90"));
}

#[test]
fn a_horizontal_chart_has_a_grid_line_at_every_value_label() {
    // The value axis of a horizontal chart is the top one: its grid lines run down the plot.
    for (text, axis) in [
        ("xychart\n  y-axis 0 --> 10\n  bar [5, 3]\n", "left-axis"),
        (
            "xychart horizontal\n  y-axis 0 --> 10\n  bar [5, 3]\n",
            "top-axis",
        ),
    ] {
        let svg = draw(text);
        let grid = svg
            .split("<g class=\"chart-grid\"")
            .nth(1)
            .and_then(|rest| rest.split("</g>").next())
            .expect("the grid");
        let labels = svg
            .split(&format!("<g class=\"{axis}\">"))
            .nth(1)
            .and_then(|rest| rest.split("<g class=\"ticks\">").next())
            .expect("the value axis");
        let lines = grid.matches("<line ").count();
        assert!(lines > 1, "{axis}: {grid}");
        assert_eq!(lines, labels.matches("<text ").count(), "{axis}");
    }
}

#[test]
fn a_chart_without_a_plot_is_an_error() {
    let result = draw_with("xychart\n  title \"Only\"\n", &[], false);
    assert!(matches!(result, Err(RenderError::Layout(_))), "{result:?}");
}

/// A chart without a plot fails with Mermaid 13's message (`XYCHART_NO_PLOT`, #508), whatever else
/// it declares.
#[test]
fn a_chart_without_a_plot_names_the_missing_plot() {
    for text in [
        "xychart\n  title \"Only\"\n",
        "xychart\n  title No plot\n  x-axis [a, b]\n",
    ] {
        let result = draw_with(text, &[], false);
        assert!(
            matches!(&result, Err(RenderError::Layout(message))
                if message == "No Plot to render, please provide a plot with some data"),
            "{result:?}"
        );
    }
}

#[test]
fn an_entity_placeholder_in_the_title_reads_as_an_entity() {
    // `#quot;` is `&quot;` on the page, which the browser reads as a quotation mark.
    let svg = draw("xychart\n  title \"#quot;hi#quot;\"\n  line [1]\n");
    assert!(svg.contains(">&quot;hi&quot;</text>"), "{svg}");
}

#[test]
fn the_root_is_as_wide_as_its_container_allows() {
    let svg = draw("xychart\n  line [1, 2]\n");
    assert!(
        svg.contains("width=\"100%\" style=\"max-width: 700px;\""),
        "{svg}"
    );
    // The empty groups the reference writes before `main` and last are written as empty elements.
    assert!(
        svg.ends_with("<g class=\"mermaid-tmp-group\"/></svg>"),
        "{svg}"
    );
}

#[test]
fn numeric_ticks_use_a_sparse_scale_and_share_the_bar_origin() {
    let svg = draw("xychart\n x-axis [a, b]\n y-axis 0 --> 500\n bar [100, 430]\n");
    let ticks = elements(&svg, "text", "font-variant-numeric:tabular-nums");
    assert_eq!(ticks.len(), 6);
    let zero = ticks.iter().find(|t| t.contains(">0</text>")).unwrap();
    let origin = bar_ys(elements(&svg, "path", "stroke-width=\"0\"")[0])[0];
    assert!(
        zero.contains(&format!(", {origin}) rotate")),
        "{zero} {origin}"
    );
}

#[test]
fn horizontal_bars_put_each_label_on_the_correct_side_of_zero() {
    let text = "xychart horizontal\n x-axis [a,b,c,d]\n y-axis -100 --> 100\n bar [-80,-1,1,80]\n";
    for outside in [false, true] {
        let mut settings = labels_on();
        settings.push(("showDataLabelOutsideBar", Value::Bool(outside)));
        let svg = draw_with(text, &settings, false).unwrap();
        let labels = elements(&svg, "text", "font-size=\"16px\"");
        for (value, anchor) in [
            ("-80", if outside { "end" } else { "start" }),
            ("-1", "end"),
            ("1", "start"),
            ("80", if outside { "start" } else { "end" }),
        ] {
            let label = labels
                .iter()
                .find(|l| l.contains(&format!(">{value}</text>")))
                .unwrap();
            assert!(
                label.contains(&format!("text-anchor=\"{anchor}\"")),
                "{label}"
            );
        }
    }
}
