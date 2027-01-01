//! The xychart diagram: `xychartRenderer.ts` of the reference, over the chart builder in
//! `builder`. The quirks of the reference (`docs/diagrams/xychart.md`) are reproduced where the
//! reference writes them, except one: the typed configuration
//! reads a numeric string such as a `titlePadding` of `"5"` as a number, which the reference joins.

mod builder;
mod config;

use ferrigura_model::config::XYChartConfig;
use ferrigura_model::value::NumberText;
use ferrigura_model::xychart::XyChartDiagram;
use ferrigura_text::{EmbeddedFamily, FontStyle, FontWeight, Run};

use crate::RenderError;
use crate::a11y;
use crate::chart_label::{ChartLabel, TextAnchor, emphasis_face};
use crate::common::d3::js_number;
use crate::common::style::base_style_sheet;
use crate::common::viewbox::configure_svg_size;
use crate::common::{Element, decode_entities};
use crate::context::Context;
use crate::svg::entity_markup;
use builder::interfaces::{
    Drawable, HorizontalPos, PathElem, PlotData, RectElem, TextElem, VerticalPos,
};

/// The XML namespace of the root element.
const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";
/// The width of a character as a share of the font size, which the reference estimates the label's
/// width with (`charWidthFactor`).
const CHAR_WIDTH_FACTOR: f64 = 0.7;
/// The space between a horizontal bar's end and its label (`rightMargin`).
const RIGHT_MARGIN: f64 = 10.0;
/// The space between a vertical bar's top and its label (`yOffset`).
const Y_OFFSET: f64 = 10.0;

/// The corner radius of a bar's value end.
const BAR_RADIUS: f64 = 7.0;
/// The largest font size of a bar's data label: the size of a line's point value, so that a wide
/// bar does not set its number in display type.
const DATA_LABEL_SIZE: f64 = 16.0;

/// The end of a bar that shows its value: the side away from the line the bar starts from. Only
/// that end is rounded, so that the base stands flat on its line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueEnd {
    Top,
    Bottom,
    Right,
    Left,
}

impl ValueEnd {
    /// The value end of a bar with a finite box. A bar starts at `zero` where the value axis
    /// holds it, else at the edge of the plot that the axis starts from; a bar that starts at
    /// `zero` and reaches down or to the left shows a negative value.
    fn of(rect: &RectElem, zero: Option<f64>, horizontal: bool) -> Option<Self> {
        let y = rect.y?;
        let finite = [rect.x, y, rect.width, rect.height]
            .iter()
            .all(|value| value.is_finite());
        if !finite || rect.width < 0.0 || rect.height < 0.0 {
            return None;
        }
        // A bar of a negative value ends at zero and starts on the far side of it.
        let at_zero = |edge: f64| zero.is_some_and(|zero| (edge - zero).abs() < 1e-9);
        Some(if horizontal {
            if at_zero(rect.x + rect.width) && !at_zero(rect.x) {
                Self::Left
            } else {
                Self::Right
            }
        } else if at_zero(y) && !at_zero(y + rect.height) {
            Self::Bottom
        } else {
            Self::Top
        })
    }
}

/// A bar as a path: a rectangle whose value end has rounded corners and whose base is square.
fn bar_element(rect: &RectElem, end: ValueEnd) -> Element {
    let (left, top) = (rect.x, rect.y.unwrap_or(f64::NAN));
    let (right, bottom) = (left + rect.width, top + rect.height);
    let along = match end {
        ValueEnd::Top | ValueEnd::Bottom => rect.height,
        ValueEnd::Right | ValueEnd::Left => rect.width,
    };
    let across = match end {
        ValueEnd::Top | ValueEnd::Bottom => rect.width,
        ValueEnd::Right | ValueEnd::Left => rect.height,
    };
    let r = BAR_RADIUS.min(across / 2.0).min(along).max(0.0);
    let n = js_number;
    let arc = format!("A{},{} 0 0 1 ", n(r), n(r));
    let d = match end {
        ValueEnd::Top => format!(
            "M{},{}V{}{arc}{},{}H{}{arc}{},{}V{}Z",
            n(left),
            n(bottom),
            n(top + r),
            n(left + r),
            n(top),
            n(right - r),
            n(right),
            n(top + r),
            n(bottom)
        ),
        ValueEnd::Bottom => format!(
            "M{},{}V{}{arc}{},{}H{}{arc}{},{}V{}Z",
            n(right),
            n(top),
            n(bottom - r),
            n(right - r),
            n(bottom),
            n(left + r),
            n(left),
            n(bottom - r),
            n(top)
        ),
        ValueEnd::Right => format!(
            "M{},{}H{}{arc}{},{}V{}{arc}{},{}H{}Z",
            n(left),
            n(top),
            n(right - r),
            n(right),
            n(top + r),
            n(bottom - r),
            n(right - r),
            n(bottom),
            n(left)
        ),
        ValueEnd::Left => format!(
            "M{},{}H{}{arc}{},{}V{}{arc}{},{}H{}Z",
            n(right),
            n(bottom),
            n(left + r),
            n(left),
            n(bottom - r),
            n(top + r),
            n(left + r),
            n(top),
            n(right)
        ),
    };
    Element::new("path")
        .with("d", d)
        .with("fill", rect.fill.clone())
        .with("stroke", rect.stroke_fill.clone())
        .with_num("stroke-width", rect.stroke_width)
}

fn chart_theme(
    tokens: &ferrigura_model::theme::ThemeTokens,
    tone: crate::style::Tone,
    outside: bool,
) -> (builder::interfaces::ThemeConfig, String) {
    let mut theme = config::theme_config(tokens.xy_chart.as_ref());
    // A label beside its bar stands on the background, in the title's color, unless the theme
    // sets one color for every label.
    let mut outside_label_fill = theme.data_label_color.clone();
    if tokens
        .xy_chart
        .as_ref()
        .is_none_or(|xy| xy.data_label_color.text().is_none())
    {
        outside_label_fill = theme.title_color.clone();
        theme.data_label_color = if outside {
            theme.title_color.clone()
        } else {
            crate::style::series_text(tone).to_owned()
        };
    }
    (theme, outside_label_fill)
}

/// Use the same series slot for the plot and its legend, even when only
/// some of the plots have a title. Explicit palettes apply in both tones.
fn adaptive_rules(
    input: &Context<'_, XyChartDiagram, XYChartConfig>,
    horizontal: bool,
    plots: &[PlotData],
) -> String {
    use crate::style::Tone;
    let Some(dark) = input.theme.dark else {
        return String::new();
    };
    let light = input.theme.light;
    let outside = input.section.show_data_label_outside_bar;
    let (a, a_outside) = chart_theme(light, Tone::Light, outside);
    let (b, b_outside) = chart_theme(dark, Tone::Dark, outside);
    let mut css = crate::common::style::ChartColors::new(input.id);
    css.paint(
        ".background",
        "fill",
        &a.background_color,
        &b.background_color,
    );
    css.paint(
        ".line-points circle",
        "stroke",
        &a.background_color,
        &b.background_color,
    );
    css.paint(".chart-grid", "stroke", &a.title_color, &b.title_color);
    for selector in [".chart-title text", ".point-value"] {
        css.paint(selector, "fill", &a.title_color, &b.title_color);
    }
    css.paint(
        ".legend text",
        "fill",
        &a.legend_text_color,
        &b.legend_text_color,
    );
    css.paint(
        ".value-inside",
        "fill",
        &a.data_label_color,
        &b.data_label_color,
    );
    css.paint(".value-outside", "fill", &a_outside, &b_outside);
    let (x, y) = if horizontal {
        ("left", "top")
    } else {
        ("bottom", "left")
    };
    for (side, first, second) in [(x, &a.x_axis, &b.x_axis), (y, &a.y_axis, &b.y_axis)] {
        let axis = format!(".{side}-axis");
        css.paint(
            &format!("{axis} .label text"),
            "fill",
            &first.label_color,
            &second.label_color,
        );
        css.paint(
            &format!("{axis} .title text"),
            "fill",
            &first.title_color,
            &second.title_color,
        );
        css.paint(
            &format!("{axis} .ticks path"),
            "stroke",
            &first.tick_color,
            &second.tick_color,
        );
        let class = if side == "left" {
            "axisl-line"
        } else {
            "axis-line"
        };
        css.paint(
            &format!("{axis} .{class} path"),
            "stroke",
            &first.axis_line_color,
            &second.axis_line_color,
        );
        if side == "left" {
            css.paint(
                ".chart-baseline",
                "stroke",
                &first.axis_line_color,
                &second.axis_line_color,
            );
        }
    }
    let palette = |tokens: &ferrigura_model::theme::ThemeTokens| {
        tokens
            .xy_chart
            .as_ref()
            .and_then(|xy| xy.plot_color_palette.text())
            .unwrap_or_default()
    };
    let light = palette(light);
    let dark = palette(dark);
    if light != dark {
        let colors = light.split(',').cycle().zip(dark.split(',').cycle());
        for (i, (plot, (a, b))) in plots.iter().zip(colors).enumerate() {
            let (a, b) = (a.trim(), b.trim());
            match plot {
                PlotData::Bar { fill, .. } if fill == a => {
                    css.paint(&format!(".bar-plot-{i} .bar"), "fill", a, b);
                    css.paint(
                        &format!(".legend .markers [data-series='{i}']"),
                        "fill",
                        a,
                        b,
                    );
                }
                PlotData::Line { stroke_fill, .. } if stroke_fill == a => {
                    css.paint(&format!(".line-plot-{i} .series-line"), "stroke", a, b);
                    css.paint(&format!(".line-plot-{i} .line-points circle"), "fill", a, b);
                    css.paint(&format!(".line-plot-{i} .labels text"), "fill", a, b);
                    css.paint(
                        &format!(".legend .markers [data-series='{i}']"),
                        "stroke",
                        a,
                        b,
                    );
                }
                _ => {}
            }
        }
    }
    css.finish()
}

/// Renders the diagram to an SVG document.
///
/// # Errors
///
/// Returns an error if the chart has no plot, if a bar's label has no value to read, or if the
/// default font cannot be read.
pub fn render(input: &Context<'_, XyChartDiagram, XYChartConfig>) -> Result<String, RenderError> {
    render_with_animation(input, None)
}

/// Renders an XY chart with optional line traces and baseline-to-value bar reveals.
///
/// # Errors
/// Returns the errors of [`render`], or an option error if the speed overflows the timing.
pub fn render_with_animation(
    input: &Context<'_, XyChartDiagram, XYChartConfig>,
    animation: Option<crate::animation::Animation>,
) -> Result<String, RenderError> {
    render_with_tone(input, animation, crate::style::Tone::Light)
}

/// [`render_with_animation`] for the given rendering tone
/// (`docs/decisions/0023-the-default-rendering.md`). Where the theme gives no data label color,
/// the tone selects the series' text color on a bar and the title color beside it.
///
/// # Errors
/// Returns the errors of [`render_with_animation`].
pub fn render_with_tone(
    input: &Context<'_, XyChartDiagram, XYChartConfig>,
    animation: Option<crate::animation::Animation>,
    tone: crate::style::Tone,
) -> Result<String, RenderError> {
    let mut drawing = animation.map(|options| crate::animation::Drawing::new(input.id, options));
    let mut plot_times = std::collections::HashMap::new();
    let mut plot_starts = std::collections::HashMap::new();
    let diagram = input.diagram;
    let tokens = input.theme.light;
    let mut config = config::chart_config(input.section, diagram.orientation == "horizontal");
    config.fonts = input.text_fonts();
    config.markdown = input.globals.markdown_always_on(None, false);
    let primary = config.fonts.face(FontWeight::Normal, FontStyle::Normal)?;
    let (theme, outside_label_fill) =
        chart_theme(tokens, tone, input.section.show_data_label_outside_bar);
    let adaptive = input.theme.dark.is_some();
    let data = config::chart_data(diagram);

    let mut guides = builder::Guides::default();
    let shapes = builder::build(&config, &data, &theme, &mut guides)?;
    let mixed = !guides.points.is_empty() && !config.show_data_label;

    let mut main = vec![Node::Element(
        Element::new("rect")
            .with_num("width", config.width)
            .with_num("height", config.height)
            .with("class", "background")
            .with("fill", theme.background_color.clone()),
    )];
    {
        let b = guides.bounds;
        let mut grid = Element::new("g")
            .with("class", "chart-grid")
            .with("stroke", theme.title_color.clone())
            .with("opacity", "0.11");
        for shape in &shapes {
            if let Drawable::Text { groups, data } = shape
                && groups.len() == 2
                && groups[1] == "label"
                // The value axis: the left one, or the top one of a horizontal chart.
                && groups[0]
                    == if config.horizontal {
                        "top-axis"
                    } else {
                        "left-axis"
                    }
            {
                for tick in data {
                    let (x, y, xx, yy) = if config.horizontal {
                        (tick.x, b.y, tick.x, b.y + b.height)
                    } else {
                        (b.x, tick.y, b.x + b.width, tick.y)
                    };
                    grid.push_child(
                        Element::new("line")
                            .with_num("x1", x)
                            .with_num("x2", xx)
                            .with_num("y1", y)
                            .with_num("y2", yy),
                    );
                }
            }
        }
        main.push(Node::Element(grid));
        // The line the bars reach both ways from, in the weight of an axis line.
        let bars = data
            .plots
            .iter()
            .any(|plot| matches!(plot, PlotData::Bar { .. }));
        if let Some(zero) = guides.zero.filter(|_| bars && guides.crosses_zero) {
            let (x, y, xx, yy) = if config.horizontal {
                (zero, b.y, zero, b.y + b.height)
            } else {
                (b.x, zero, b.x + b.width, zero)
            };
            let axis = if config.horizontal {
                &theme.x_axis
            } else {
                &theme.y_axis
            };
            main.push(Node::Element(
                Element::new("line")
                    .with("class", "chart-baseline")
                    .with_num("x1", x)
                    .with_num("x2", xx)
                    .with_num("y1", y)
                    .with_num("y2", yy)
                    .with("stroke", axis.axis_line_color.clone())
                    .with("stroke-width", "2")
                    .with("opacity", "0.23"),
            ));
        }
    }
    let mut texts: Vec<String> = Vec::new();
    // The labels of several lines or styled runs, and the text drawn at weight 600, which takes
    // the bold face once a label embeds it.
    let mut labels: Vec<ChartLabel> = Vec::new();
    let mut emphasis: Vec<String> = Vec::new();
    for shape in &shapes {
        if shape.is_empty() {
            continue;
        }
        let parent = group_children(&mut main, shape.groups());
        let plot = shape.groups().first().is_some_and(|group| group == "plot");
        let plot_id = shape
            .groups()
            .get(1)
            .map(String::as_str)
            .unwrap_or_default();
        // Legend markers are grouped by type, but their labels follow plot order.
        // Match through the original plot index, including plots without a title.
        let legend_items: Vec<_> = if (drawing.is_some() || adaptive)
            && shape
                .groups()
                .first()
                .is_some_and(|group| group == "legend")
        {
            data.plots
                .iter()
                .enumerate()
                .filter(|(_, plot)| {
                    !plot.title().is_empty()
                        && match shape {
                            Drawable::Rect { .. } => matches!(plot, PlotData::Bar { .. }),
                            Drawable::Path { .. } => matches!(plot, PlotData::Line { .. }),
                            Drawable::Text { .. } => true,
                        }
                })
                .map(|(index, plot)| {
                    let kind = match plot {
                        PlotData::Bar { .. } => "bar",
                        PlotData::Line { .. } => "line",
                    };
                    (
                        index,
                        plot_starts
                            .get(&format!("{kind}-plot-{index}"))
                            .copied()
                            .unwrap_or_default(),
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        match shape {
            Drawable::Rect { data: bars, .. } => {
                for (index, rect) in bars.iter().enumerate() {
                    let end = plot
                        .then(|| ValueEnd::of(rect, guides.zero, config.horizontal))
                        .flatten();
                    let mut element = match end {
                        Some(end) => bar_element(rect, end),
                        None => rect_element(rect),
                    };
                    if plot {
                        if adaptive {
                            element.set("class", "bar");
                        }
                        if end.is_none() {
                            let radius = js_number(
                                BAR_RADIUS
                                    .min(rect.width / 2.0)
                                    .min(rect.height / 2.0)
                                    .max(0.0),
                            );
                            element.set("rx", radius);
                        }
                        if mixed {
                            element.set("fill-opacity", "0.23");
                        }
                    }
                    if plot && let Some(drawing) = &mut drawing {
                        let bounds = crate::unified::geom::BBox::new(
                            rect.x,
                            rect.y.unwrap_or(f64::NAN),
                            rect.width,
                            rect.height,
                        );
                        let back = matches!(end, Some(ValueEnd::Bottom | ValueEnd::Left));
                        let (svg, timing) =
                            drawing.bar(&element.render(), bounds, config.horizontal, back)?;
                        element = Element::new("g").raw_text(svg);
                        plot_starts.entry(plot_id.to_owned()).or_insert(timing);
                        plot_times.insert(plot_id.to_owned(), timing);
                    }
                    if adaptive && let Some((series, _)) = legend_items.get(index) {
                        element.set("data-series", series.to_string());
                    }
                    element = reveal_legend(
                        element,
                        legend_items.get(index).map(|(_, time)| time),
                        drawing.as_mut(),
                    );
                    parent.push(Node::Element(element));
                }
                // A legend marker is a rectangle too, and carries no value.
                if config.show_data_label && plot {
                    for label in
                        data_labels(bars, &config, &theme, guides.zero, &outside_label_fill)
                    {
                        texts.push(label.text.clone());
                        let mut element = label.element(&primary);
                        if adaptive {
                            element.set(
                                "class",
                                if label.outside {
                                    "value-outside"
                                } else {
                                    "value-inside"
                                },
                            );
                        }
                        if let (Some(drawing), Some(timing)) =
                            (&mut drawing, plot_times.get(plot_id))
                        {
                            element = Element::new("g").raw_text(drawing.fade(
                                &element.render(),
                                crate::animation::Timing {
                                    start: timing.end(),
                                    duration: 80.0,
                                },
                                "label",
                            ));
                        }
                        parent.push(Node::Element(element));
                    }
                }
            }
            Drawable::Text { data: items, .. } => {
                let title = shape.groups().first().is_some_and(|s| s == "chart-title");
                let emphasized = crate::svg::chart_emphasis(&primary);
                for (index, text) in items.iter().enumerate() {
                    let weight = (title && emphasized == "600").then_some(FontWeight::Number(600));
                    let rich = builder::text::label(
                        &config.fonts,
                        &text.text,
                        text.font_size,
                        config.markdown,
                        weight,
                    )?;
                    let mut element = match &rich {
                        Some(rich) => rich_text_element(text, rich, title),
                        None => {
                            texts.push(decode_entities(&text.text).into_owned());
                            if title {
                                emphasis.push(decode_entities(&text.text).into_owned());
                            }
                            text_element(text, &primary)
                        }
                    };
                    if let Some(rich) = rich {
                        labels.push(rich);
                    }
                    if shape.groups().get(1).is_some_and(|group| group == "label")
                        && shape.groups()[0]
                            == if config.horizontal {
                                "top-axis"
                            } else {
                                "left-axis"
                            }
                    {
                        element.set("style", "font-variant-numeric:tabular-nums");
                    }
                    if title {
                        element.set("text-anchor", "start");
                        element.set(
                            "transform",
                            format!("translate(10, {})", NumberText(text.y)),
                        );
                        element.set("font-weight", emphasized);
                    }
                    if plot
                        && let (Some(drawing), Some(timing)) =
                            (&mut drawing, plot_times.get(plot_id))
                    {
                        element = Element::new("g").raw_text(drawing.fade(
                            &element.render(),
                            crate::animation::Timing {
                                start: timing.end(),
                                duration: 80.0,
                            },
                            "label",
                        ));
                    }
                    element = reveal_legend(
                        element,
                        legend_items.get(index).map(|(_, time)| time),
                        drawing.as_mut(),
                    );
                    parent.push(Node::Element(element));
                }
            }
            Drawable::Path { data: paths, .. } => {
                for (index, path) in paths.iter().enumerate() {
                    let mut element = path_element(path);
                    if plot {
                        if adaptive {
                            element.set("class", "series-line");
                        }
                        element.set_num("stroke-width", path.stroke_width.max(2.6));
                        element.set("stroke-linejoin", "round");
                    } else if shape.groups().first().is_some_and(|g| g.ends_with("-axis")) {
                        element.set("opacity", "0.18");
                    }
                    if plot && let Some(drawing) = &mut drawing {
                        let (svg, timing) = drawing.path(
                            &element.render(),
                            &path.path,
                            (path.stroke_width * 4.0 + 24.0).max(32.0),
                        )?;
                        element = Element::new("g").raw_text(svg);
                        plot_starts.entry(plot_id.to_owned()).or_insert(timing);
                        plot_times.insert(plot_id.to_owned(), timing);
                    }
                    if adaptive && let Some((series, _)) = legend_items.get(index) {
                        element.set("data-series", series.to_string());
                    }
                    element = reveal_legend(
                        element,
                        legend_items.get(index).map(|(_, time)| time),
                        drawing.as_mut(),
                    );
                    parent.push(Node::Element(element));
                    if let Some(points) = guides.points.get(plot_id) {
                        let mut marks = Element::new("g").with("class", "line-points");
                        let mut previous: Option<(f64, f64)> = None;
                        for (x, y, value) in points {
                            if previous
                                .is_some_and(|(a, b)| (a - x).abs() < 12.0 && (b - y).abs() < 12.0)
                            {
                                continue;
                            }
                            previous = Some((*x, *y));
                            marks.push_child(
                                Element::new("circle")
                                    .with_num("cx", *x)
                                    .with_num("cy", *y)
                                    .with("r", "5")
                                    .with("fill", path.stroke_fill.clone())
                                    .with("stroke", theme.background_color.clone())
                                    .with("stroke-width", "2"),
                            );
                            if let Some(text) = value {
                                let width =
                                    ferrigura_text::measure_box(&primary, text, 16.0)?.width();
                                let b = guides.bounds;
                                let span = if config.horizontal { b.height } else { b.width }
                                    / points.len() as f64;
                                let (tx, ty) = if config.horizontal {
                                    (x + width / 2.0 + 12.0, *y)
                                } else {
                                    (*x, y - 22.0)
                                };
                                if span
                                    >= if config.horizontal {
                                        24.0
                                    } else {
                                        width + 12.0
                                    }
                                    && tx - width / 2.0 >= b.x
                                    && tx + width / 2.0 <= b.x + b.width
                                    && ty - 10.0 >= b.y
                                    && ty + 10.0 <= b.y + b.height
                                {
                                    texts.push(text.clone());
                                    emphasis.push(text.clone());
                                    marks.push_child(
                                        Element::new("text")
                                            .with("class", "point-value")
                                            .with_num("x", tx)
                                            .with_num("y", ty)
                                            .with("text-anchor", "middle")
                                            .with("dominant-baseline", "middle")
                                            .with("font-size", "16")
                                            .with(
                                                "font-weight",
                                                crate::svg::chart_emphasis(&primary),
                                            )
                                            .with("fill", theme.title_color.clone())
                                            .raw_text(crate::svg::label_markup(text, &primary)),
                                    );
                                }
                            }
                        }
                        if let (Some(drawing), Some(timing)) =
                            (&mut drawing, plot_times.get(plot_id))
                        {
                            marks = Element::new("g").raw_text(drawing.fade(
                                &marks.render(),
                                crate::animation::Timing {
                                    start: timing.end(),
                                    duration: 80.0,
                                },
                                "label",
                            ));
                        }
                        parent.push(Node::Element(marks));
                    }
                }
            }
        }
    }

    // The fonts: every character the chart draws, in the sans face (regular).
    let drawn: String = texts.concat();
    let emphasized: String = emphasis.concat();
    let mut runs = vec![Run {
        text: &drawn,
        face: &primary,
    }];
    runs.extend(labels.iter().flat_map(ChartLabel::text_runs));
    if let Some(face) = emphasis_face(&mut labels.iter()) {
        runs.push(Run {
            text: &emphasized,
            face,
        });
    }
    let families: Vec<EmbeddedFamily> = ferrigura_text::embed::embed_with_figures(&runs, true)?;
    let font_family = primary.css_reference().unwrap_or_else(|| {
        families.first().map_or_else(
            || {
                tokens
                    .font_family
                    .text()
                    .unwrap_or_else(|| "sans-serif".to_owned())
            },
            |family| family.css_family.clone(),
        )
    });
    let font_size = tokens.font_size.text().unwrap_or_else(|| "16px".to_owned());
    let style = base_style_sheet(
        input.id,
        input.theme,
        &font_family,
        &font_size,
        &families,
        &adaptive_rules(input, config.horizontal, &data.plots),
    );

    let title = decode_entities(&diagram.acc_title);
    let description = decode_entities(&diagram.acc_descr);
    let mut root = Element::new("svg")
        .with("id", input.id.to_owned())
        .with("xmlns", SVG_NAMESPACE);
    // `configureSvgSize(svg, height, width, true)`: the width is a percentage, the size is the style.
    configure_svg_size(&mut root, config.height, config.width, true);
    root.set(
        "viewBox",
        format!(
            "0 0 {} {}",
            NumberText(config.width),
            NumberText(config.height)
        ),
    );
    root.set("role", a11y::SVG_ROLE);
    root.set("aria-roledescription", "xychart");
    if !description.is_empty() {
        root.set("aria-describedby", a11y::description_id(input.id));
    }
    if !title.is_empty() {
        root.set("aria-labelledby", a11y::title_id(input.id));
        root.push_child(
            Element::new("title")
                .with("id", a11y::title_id(input.id))
                .raw_text(markup(&title)),
        );
    }
    if !description.is_empty() {
        root.push_child(
            Element::new("desc")
                .with("id", a11y::description_id(input.id))
                .raw_text(markup(&description)),
        );
    }
    root.push_child(Element::new("style").raw_text(style));
    // The empty group `mermaidAPI` appends before the renderer draws (`mermaidAPI.ts:419`).
    root.push_child(Element::new("g"));
    let mut main_element = Element::new("g").with("class", "main");
    for node in main {
        main_element.push_child(node.into_element());
    }
    root.push_child(main_element);
    // The group the measurement appends to, which the reference leaves empty.
    root.push_child(Element::new("g").with("class", "mermaid-tmp-group"));
    if let Some(drawing) = drawing {
        root.push_child(Element::new("g").raw_text(drawing.finish()));
    }
    Ok(root.render())
}

fn reveal_legend(
    element: Element,
    timing: Option<&crate::animation::Timing>,
    drawing: Option<&mut crate::animation::Drawing>,
) -> Element {
    if let (Some(timing), Some(drawing)) = (timing, drawing) {
        Element::new("g").raw_text(drawing.legend(&element.render(), *timing))
    } else {
        element
    }
}

/// A node of the drawing: a group that holds more nodes, or an element. The groups are the classes
/// of `getGroup`: a group is created with its first element and holds the elements that follow.
enum Node {
    Group { class: String, children: Vec<Node> },
    Element(Element),
}

impl Node {
    fn into_element(self) -> Element {
        match self {
            Self::Group { class, children } => {
                let mut group = Element::new("g").with("class", class);
                for child in children {
                    group.push_child(child.into_element());
                }
                group
            }
            Self::Element(element) => element,
        }
    }
}

/// `getGroup(groupTexts)`: the group at the end of the classes, created where it is missing. The
/// children of a group are the nodes that the shapes append to it, in order.
fn group_children<'a>(children: &'a mut Vec<Node>, classes: &[String]) -> &'a mut Vec<Node> {
    let mut current = children;
    for class in classes {
        let index = match current
            .iter()
            .position(|node| matches!(node, Node::Group { class: name, .. } if name == class))
        {
            Some(index) => index,
            None => {
                current.push(Node::Group {
                    class: class.clone(),
                    children: Vec::new(),
                });
                current.len() - 1
            }
        };
        current = match &mut current[index] {
            Node::Group { children, .. } => children,
            Node::Element(_) => unreachable!("a group is never an element"),
        };
    }
    current
}

/// A rectangle as the reference writes it: `x`, `y` (when the value is there), `width`, `height`,
/// `fill`, `stroke` and `stroke-width`.
fn rect_element(rect: &RectElem) -> Element {
    let mut element = Element::new("rect").with_num("x", rect.x);
    if let Some(y) = rect.y {
        element.set_num("y", y);
    }
    element
        .with_num("width", rect.width)
        .with_num("height", rect.height)
        .with("fill", rect.fill.clone())
        .with("stroke", rect.stroke_fill.clone())
        .with_num("stroke-width", rect.stroke_width)
}

/// A path: its `d`, its fill (`none` when it has none), its stroke and its width.
fn path_element(path: &PathElem) -> Element {
    Element::new("path")
        .with("d", path.path.clone())
        .with(
            "fill",
            path.fill.clone().unwrap_or_else(|| "none".to_owned()),
        )
        .with("stroke", path.stroke_fill.clone())
        .with_num("stroke-width", path.stroke_width)
}

/// The markup of a text: the text escaped as the DOM serializes it, then the placeholders of
/// `encodeEntities` decoded on the markup, as the reference decodes its final SVG (`utils.ts`
/// 904-906). A placeholder of `#name;` therefore reads as an entity in the browser.
fn markup(text: &str) -> String {
    entity_markup(text)
}

/// A text, with its position in the transform (`translate(x, y) rotate(r)`), as the reference
/// writes it.
fn text_element(text: &TextElem, face: &ferrigura_text::Face) -> Element {
    let rotation = if text.rotation.is_nan() || text.rotation == 0.0 {
        0.0
    } else {
        text.rotation
    };
    let baseline = match text.vertical_pos {
        VerticalPos::Top => "text-before-edge",
        VerticalPos::Middle => "middle",
    };
    let anchor = match text.horizontal_pos {
        HorizontalPos::Left => "start",
        HorizontalPos::Right => "end",
        HorizontalPos::Center => "middle",
    };
    Element::new("text")
        .with("x", "0")
        .with("y", "0")
        .with("fill", text.fill.clone())
        .with_num("font-size", text.font_size)
        .with("dominant-baseline", baseline)
        .with("text-anchor", anchor)
        .with(
            "transform",
            format!(
                "translate({}, {}) rotate({})",
                NumberText(text.x),
                NumberText(text.y),
                NumberText(rotation)
            ),
        )
        .raw_text(crate::svg::label_markup(&text.text, face))
}

/// A text of several lines or styled runs ([`builder::text::label`]), placed as [`text_element`]
/// places a line: its lines start at the edge the text's baseline names (the top, or the middle
/// of the block) and are anchored as the text is. The chart's title starts at its `x`.
fn rich_text_element(text: &TextElem, rich: &ChartLabel, title: bool) -> Element {
    let rotation = if text.rotation.is_nan() || text.rotation == 0.0 {
        0.0
    } else {
        text.rotation
    };
    let (baseline, first) = match text.vertical_pos {
        VerticalPos::Top => ("text-before-edge", 0.0),
        VerticalPos::Middle => ("middle", -rich.extra_height() / 2.0),
    };
    let anchor = match text.horizontal_pos {
        _ if title => TextAnchor::Start,
        HorizontalPos::Left => TextAnchor::Start,
        HorizontalPos::Right => TextAnchor::End,
        HorizontalPos::Center => TextAnchor::Middle,
    };
    let mut lines = String::new();
    rich.write_lines(&mut lines, anchor, 0.0, first);
    Element::new("text")
        .with("fill", text.fill.clone())
        .with_num("font-size", text.font_size)
        .with("dominant-baseline", baseline)
        .with("text-anchor", "start")
        .with("style", "text-anchor:start")
        .with(
            "transform",
            format!(
                "translate({}, {}) rotate({})",
                NumberText(text.x),
                NumberText(text.y),
                NumberText(rotation)
            ),
        )
        .raw_text(lines)
}

/// A data label of a bar: its text, its anchor, its baseline and its font size, all as the
/// reference writes them on the `text` element.
struct DataLabel {
    outside: bool,
    text: String,
    x: f64,
    y: f64,
    anchor: &'static str,
    baseline: &'static str,
    fill: String,
    font_size: f64,
}

impl DataLabel {
    fn element(&self, face: &ferrigura_text::Face) -> Element {
        Element::new("text")
            .with_num("x", self.x)
            .with_num("y", self.y)
            .with("text-anchor", self.anchor)
            .with("dominant-baseline", self.baseline)
            .with("fill", self.fill.clone())
            .with("font-size", format!("{}px", NumberText(self.font_size)))
            .raw_text(crate::svg::label_markup(&self.text, face))
    }
}

/// The data labels of a bar shape (`xychartRenderer.ts` 102-227), sized and placed by the
/// default: every bar that has a box gets its label, at one font size for all of them. The size
/// is what the narrowest bar holds across, at most [`DATA_LABEL_SIZE`]; a label stands inside the
/// value end of its bar where the bar is long enough for it, else beyond that end in the color
/// of a label outside. Only bars carry data labels.
fn data_labels(
    bars: &[RectElem],
    config: &builder::interfaces::ChartConfig,
    theme: &builder::interfaces::ThemeConfig,
    zero: Option<f64>,
    outside_fill: &str,
) -> Vec<DataLabel> {
    // A bar of the value zero has no length on an axis that holds zero, and still has a label.
    let along = |length: f64| length > 0.0 || (zero.is_some() && length == 0.0);
    let valid: Vec<(&RectElem, String)> = bars
        .iter()
        .filter_map(|rect| rect.value.map(|value| (rect, js_number(value))))
        .filter(|(rect, _)| {
            if config.horizontal {
                along(rect.width) && rect.height > 0.0
            } else {
                rect.width > 0.0 && along(rect.height)
            }
        })
        .collect();
    if valid.is_empty() {
        return Vec::new();
    }

    let all_outside = config.show_data_label_outside_bar;
    let inside_fill = theme.data_label_color.as_str();
    if config.horizontal {
        // Every bar is as thick as the others: the label takes 0.7 of that, as in the reference.
        let thickness = valid
            .iter()
            .map(|(rect, _)| rect.height * 0.7)
            .fold(f64::INFINITY, f64::min);
        let font = js_floor(thickness.min(DATA_LABEL_SIZE));
        valid
            .iter()
            .map(|(rect, label)| {
                // A label stands at the value end of its bar: the left one of a negative value.
                let left = ValueEnd::of(rect, zero, true) == Some(ValueEnd::Left);
                let outside = all_outside || !fits_horizontally(rect, label, font);
                DataLabel {
                    outside,
                    text: label.clone(),
                    x: match (left, outside) {
                        (false, true) => rect.x + rect.width + RIGHT_MARGIN,
                        (false, false) => rect.x + rect.width - RIGHT_MARGIN,
                        (true, true) => rect.x - RIGHT_MARGIN,
                        (true, false) => rect.x + RIGHT_MARGIN,
                    },
                    y: rect.y.unwrap_or(f64::NAN) + rect.height / 2.0,
                    anchor: if outside == left { "end" } else { "start" },
                    baseline: "middle",
                    fill: if outside { outside_fill } else { inside_fill }.to_owned(),
                    font_size: font,
                }
            })
            .collect()
    } else {
        // The size at which the label is as wide as its bar, by the reference's estimate.
        let across = valid
            .iter()
            .map(|(rect, label)| {
                let denom = utf16_len(label) * CHAR_WIDTH_FACTOR;
                if denom > 0.0 { rect.width / denom } else { 0.0 }
            })
            .fold(f64::INFINITY, f64::min);
        let font = js_floor(across.min(DATA_LABEL_SIZE));
        valid
            .iter()
            .map(|(rect, label)| {
                // A label stands at the value end of its bar: the lower one of a negative value.
                let below = ValueEnd::of(rect, zero, false) == Some(ValueEnd::Bottom);
                let top = rect.y.unwrap_or(f64::NAN);
                let outside = all_outside || Y_OFFSET + font > rect.height;
                DataLabel {
                    outside,
                    text: label.clone(),
                    x: rect.x + rect.width / 2.0,
                    y: match (below, outside) {
                        (false, true) => top - Y_OFFSET,
                        (false, false) => top + Y_OFFSET,
                        (true, true) => top + rect.height + Y_OFFSET,
                        (true, false) => top + rect.height - Y_OFFSET,
                    },
                    anchor: "middle",
                    baseline: if outside == below { "hanging" } else { "auto" },
                    fill: if outside { outside_fill } else { inside_fill }.to_owned(),
                    font_size: font,
                }
            })
            .collect()
    }
}

/// `fitsHorizontally`: the label fits in the bar, with a margin on its right.
fn fits_horizontally(rect: &RectElem, label: &str, font: f64) -> bool {
    let text_width = font * utf16_len(label) * CHAR_WIDTH_FACTOR;
    text_width <= rect.width - RIGHT_MARGIN
}

/// `label.length`: the length in UTF-16 code units, as JavaScript counts a string.
fn utf16_len(text: &str) -> f64 {
    text.encode_utf16().count() as f64
}

/// `Math.floor`.
fn js_floor(value: f64) -> f64 {
    value.floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_placed_with_a_translate_and_a_rotation() {
        let element = text_element(
            &TextElem {
                text: "Sales".to_owned(),
                x: 10.5,
                y: 20.0,
                fill: "#000".to_owned(),
                vertical_pos: VerticalPos::Top,
                horizontal_pos: HorizontalPos::Center,
                font_size: 14.0,
                rotation: 270.0,
            },
            ferrigura_text::face(
                ferrigura_text::FontFamily::Sans,
                FontWeight::Normal,
                FontStyle::Normal,
            ),
        );
        let markup = element.render();
        assert!(markup.contains("transform=\"translate(10.5, 20) rotate(270)\""));
        assert!(markup.contains("dominant-baseline=\"text-before-edge\""));
    }

    fn bar(x: f64, y: f64, width: f64, height: f64) -> RectElem {
        RectElem {
            value: None,
            x,
            y: Some(y),
            width,
            height,
            fill: "#000".to_owned(),
            stroke_fill: "#000".to_owned(),
            stroke_width: 0.0,
        }
    }

    #[test]
    fn a_bar_is_square_at_its_base_and_round_at_its_value_end() {
        // Up from zero at 40: the corners at the top are round.
        let up = bar(0.0, 10.0, 20.0, 30.0);
        assert_eq!(ValueEnd::of(&up, Some(40.0), false), Some(ValueEnd::Top));
        assert!(
            bar_element(&up, ValueEnd::Top)
                .render()
                .contains("d=\"M0,40V17A7,7 0 0 1 7,10H13A7,7 0 0 1 20,17V40Z\"")
        );
        // Down from zero: a negative value hangs below the line.
        let down = bar(0.0, 40.0, 20.0, 30.0);
        assert_eq!(
            ValueEnd::of(&down, Some(40.0), false),
            Some(ValueEnd::Bottom)
        );
        assert!(
            bar_element(&down, ValueEnd::Bottom)
                .render()
                .contains("d=\"M20,40V63A7,7 0 0 1 13,70H7A7,7 0 0 1 0,63V40Z\"")
        );
        // Across: to the right of zero, and to the left of it.
        let right = bar(40.0, 0.0, 30.0, 20.0);
        assert_eq!(
            ValueEnd::of(&right, Some(40.0), true),
            Some(ValueEnd::Right)
        );
        let left = bar(10.0, 0.0, 30.0, 20.0);
        assert_eq!(ValueEnd::of(&left, Some(40.0), true), Some(ValueEnd::Left));
        // A bar on an axis without zero starts at the edge of the plot.
        assert_eq!(ValueEnd::of(&up, None, false), Some(ValueEnd::Top));
        assert_eq!(ValueEnd::of(&right, None, true), Some(ValueEnd::Right));
    }

    #[test]
    fn a_bar_without_a_box_keeps_the_rectangle_of_the_reference() {
        let mut absent = bar(0.0, 0.0, 20.0, f64::NAN);
        absent.y = None;
        assert_eq!(ValueEnd::of(&absent, Some(40.0), false), None);
        let outside = bar(40.0, 0.0, -30.0, 20.0);
        assert_eq!(ValueEnd::of(&outside, Some(40.0), true), None);
    }

    #[test]
    fn a_short_bar_is_no_higher_than_its_corner() {
        let short = bar(0.0, 37.0, 20.0, 3.0);
        assert!(
            bar_element(&short, ValueEnd::Top)
                .render()
                .contains("d=\"M0,40V40A3,3 0 0 1 3,37H17A3,3 0 0 1 20,40V40Z\"")
        );
    }
}
