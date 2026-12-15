//! The xychart diagram: `xychartRenderer.ts` of the reference, over the chart builder in
//! `builder`. The quirks of the reference (`docs/diagrams/xychart.md`) are reproduced where the
//! reference writes them, except one: the typed configuration
//! reads a numeric string such as a `titlePadding` of `"5"` as a number, which the reference joins.

mod builder;
mod config;

use ferrigura_model::config::XYChartConfig;
use ferrigura_model::xychart::XyChartDiagram;
use ferrigura_text::{EmbeddedFamily, FontStyle, FontWeight, Run, embed_runs};

use crate::RenderError;
use crate::a11y;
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
    render_with_design(input, animation, None)
}

/// [`render_with_animation`] in the default rendering when `design` gives its tone
/// (`docs/decisions/0023-the-default-rendering.md`). The colors are the default's theme variables;
/// what the mode decides here is a data label's color where the theme gives none: the series' text
/// color on a bar, the text color beside it.
///
/// # Errors
/// Returns the errors of [`render_with_animation`].
pub fn render_with_design(
    input: &Context<'_, XyChartDiagram, XYChartConfig>,
    animation: Option<crate::animation::Animation>,
    design: Option<crate::design::Tone>,
) -> Result<String, RenderError> {
    let mut drawing = animation.map(|options| crate::animation::Drawing::new(input.id, options));
    let mut plot_times = std::collections::HashMap::new();
    let mut plot_starts = std::collections::HashMap::new();
    let diagram = input.diagram;
    let tokens = input.theme.light;
    let mut config = config::chart_config(input.section, diagram.orientation == "horizontal");
    config.fonts = input.text_fonts();
    let primary = config.fonts.face(FontWeight::Normal, FontStyle::Normal)?;
    let mut theme = config::theme_config(tokens.xy_chart.as_ref());
    if let Some(tone) = design
        && tokens
            .xy_chart
            .as_ref()
            .is_none_or(|xy| xy.data_label_color.text().is_none())
    {
        theme.data_label_color = if input.section.show_data_label_outside_bar {
            theme.title_color.clone()
        } else {
            crate::design::series_text(tone).to_owned()
        };
    }
    let data = config::chart_data(diagram);

    // `labelData` is read before the chart is built (`xychartRenderer.ts` 17). With no plot, the
    // reference fails there.
    let first = data.plots.first().ok_or_else(|| {
        RenderError::Layout("Cannot read properties of undefined (reading 'data')".to_owned())
    })?;
    let label_data: Vec<Option<f64>> = first.data().iter().map(|point| point.y).collect();

    let mut guides = design.map(|_| builder::Guides::default());
    let shapes = builder::build(&config, &data, &theme, guides.as_mut())?;
    let mixed = guides.as_ref().is_some_and(|g| !g.points.is_empty()) && !config.show_data_label;

    let mut main = vec![Node::Element(
        Element::new("rect")
            .with("width", js_number(config.width))
            .with("height", js_number(config.height))
            .with("class", "background")
            .with("fill", theme.background_color.clone()),
    )];
    if let Some(g) = &guides {
        let b = g.bounds;
        let mut grid = Element::new("g")
            .with("class", "chart-grid")
            .with("stroke", theme.title_color.clone())
            .with("opacity", "0.14");
        for shape in &shapes {
            if let Drawable::Text { groups, data } = shape
                && groups.len() == 2
                && groups[1] == "label"
                && groups[0]
                    == if config.horizontal {
                        "bottom-axis"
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
                            .with("x1", js_number(x))
                            .with("x2", js_number(xx))
                            .with("y1", js_number(y))
                            .with("y2", js_number(yy)),
                    );
                }
            }
        }
        main.push(Node::Element(grid));
    }
    let mut texts: Vec<String> = Vec::new();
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
        let legend_times: Vec<_> = if drawing.is_some()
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
                    plot_starts
                        .get(&format!("{kind}-plot-{index}"))
                        .copied()
                        .unwrap_or_default()
                })
                .collect()
        } else {
            Vec::new()
        };
        match shape {
            Drawable::Rect { data: bars, .. } => {
                for (index, rect) in bars.iter().enumerate() {
                    let mut element = rect_element(rect);
                    if plot && design.is_some() {
                        let radius = js_number(
                            7.0_f64
                                .min(rect.width / 2.0)
                                .min(rect.height / 2.0)
                                .max(0.0),
                        );
                        element.set("rx", radius);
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
                        let (svg, timing) =
                            drawing.bar(&element.render(), bounds, config.horizontal)?;
                        element = Element::new("g").raw_text(svg);
                        plot_starts.entry(plot_id.to_owned()).or_insert(timing);
                        plot_times.insert(plot_id.to_owned(), timing);
                    }
                    element = reveal_legend(element, legend_times.get(index), drawing.as_mut());
                    parent.push(Node::Element(element));
                }
                if config.show_data_label {
                    for label in data_labels(bars, &label_data, &config, &theme)? {
                        texts.push(label.text.clone());
                        let mut element = label.element(&primary);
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
                for (index, text) in items.iter().enumerate() {
                    texts.push(decode_entities(&text.text));
                    let mut element = text_element(text, &primary);
                    if design.is_some()
                        && shape.groups().first().is_some_and(|s| s == "chart-title")
                    {
                        element.set("text-anchor", "start");
                        element.set("transform", format!("translate(6, {})", js_number(text.y)));
                        element.set("font-weight", crate::svg::chart_emphasis(&primary));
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
                    element = reveal_legend(element, legend_times.get(index), drawing.as_mut());
                    parent.push(Node::Element(element));
                }
            }
            Drawable::Path { data: paths, .. } => {
                for (index, path) in paths.iter().enumerate() {
                    let mut element = path_element(path);
                    if design.is_some() {
                        if plot {
                            element.set("stroke-width", js_number(path.stroke_width.max(2.6)));
                            element.set("stroke-linejoin", "round");
                        } else if shape.groups().first().is_some_and(|g| g.ends_with("-axis")) {
                            element.set("opacity", "0.23");
                        }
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
                    element = reveal_legend(element, legend_times.get(index), drawing.as_mut());
                    parent.push(Node::Element(element));
                    if let Some(g) = &guides
                        && let Some(points) = g.points.get(plot_id)
                    {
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
                                    .with("cx", js_number(*x))
                                    .with("cy", js_number(*y))
                                    .with("r", "5")
                                    .with("fill", path.stroke_fill.clone())
                                    .with("stroke", theme.background_color.clone())
                                    .with("stroke-width", "2"),
                            );
                            if let Some(text) = value {
                                let width =
                                    ferrigura_text::measure_box(&primary, text, 16.0)?.width();
                                let b = g.bounds;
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
                                    marks.push_child(
                                        Element::new("text")
                                            .with("class", "point-value")
                                            .with("x", js_number(tx))
                                            .with("y", js_number(ty))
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
    let runs = [Run {
        text: &drawn,
        face: &primary,
    }];
    let families: Vec<EmbeddedFamily> = embed_runs(&runs)?;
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
        "",
    );

    let title = decode_entities(&diagram.acc_title);
    let description = decode_entities(&diagram.acc_descr);
    let mut root = Element::new("svg")
        .with("id", input.id)
        .with("xmlns", SVG_NAMESPACE);
    // `configureSvgSize(svg, height, width, true)`: the width is a percentage, the size is the style.
    configure_svg_size(&mut root, config.height, config.width, true);
    root.set(
        "viewBox",
        format!(
            "0 0 {} {}",
            js_number(config.width),
            js_number(config.height)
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
    let mut element = Element::new("rect").with("x", js_number(rect.x));
    if let Some(y) = rect.y {
        element.set("y", js_number(y));
    }
    element
        .with("width", js_number(rect.width))
        .with("height", js_number(rect.height))
        .with("fill", rect.fill.clone())
        .with("stroke", rect.stroke_fill.clone())
        .with("stroke-width", js_number(rect.stroke_width))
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
        .with("stroke-width", js_number(path.stroke_width))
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
        .with("font-size", js_number(text.font_size))
        .with("dominant-baseline", baseline)
        .with("text-anchor", anchor)
        .with(
            "transform",
            format!(
                "translate({}, {}) rotate({})",
                js_number(text.x),
                js_number(text.y),
                js_number(rotation)
            ),
        )
        .raw_text(crate::svg::label_markup(&text.text, face))
}

/// A data label of a bar: its text, its anchor, its baseline and its font size, all as the
/// reference writes them on the `text` element.
struct DataLabel {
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
            .with("x", js_number(self.x))
            .with("y", js_number(self.y))
            .with("text-anchor", self.anchor)
            .with("dominant-baseline", self.baseline)
            .with("fill", self.fill.clone())
            .with("font-size", format!("{}px", js_number(self.font_size)))
            .raw_text(crate::svg::label_markup(&self.text, face))
    }
}

/// The data labels of a bar shape (`xychartRenderer.ts` 102-227): each bar that has a width and a
/// height gets its label, at one font size for all of them. A rectangle of a legend marker takes the
/// same labels, as the reference's `rect` case does.
fn data_labels(
    bars: &[RectElem],
    label_data: &[Option<f64>],
    config: &builder::interfaces::ChartConfig,
    theme: &builder::interfaces::ThemeConfig,
) -> Result<Vec<DataLabel>, RenderError> {
    // `labelData[i].toString()` for every bar, before the filter.
    let mut items: Vec<(&RectElem, String)> = Vec::with_capacity(bars.len());
    for (index, rect) in bars.iter().enumerate() {
        let value = label_data.get(index).copied().flatten().ok_or_else(|| {
            RenderError::Layout(
                "Cannot read properties of undefined (reading 'toString')".to_owned(),
            )
        })?;
        items.push((rect, js_number(value)));
    }
    let valid: Vec<(&RectElem, String)> = items
        .into_iter()
        .filter(|(rect, _)| rect.width > 0.0 && rect.height > 0.0)
        .collect();
    if valid.is_empty() {
        return Ok(Vec::new());
    }

    let outside = config.show_data_label_outside_bar;
    let fill = theme.data_label_color.clone();
    if config.horizontal {
        let candidates: Vec<f64> = valid
            .iter()
            .map(|(rect, label)| {
                let denom = utf16_len(label) * CHAR_WIDTH_FACTOR;
                let upper = if denom > 0.0 {
                    (rect.width - RIGHT_MARGIN) / denom
                } else {
                    0.0
                };
                shrink_font(rect.height * 0.7, upper, |font| {
                    fits_horizontally(rect, label, font)
                })
            })
            .collect();
        let uniform = js_floor(candidates.iter().copied().fold(f64::INFINITY, f64::min));
        Ok(valid
            .iter()
            .map(|(rect, label)| DataLabel {
                text: label.clone(),
                x: if outside {
                    rect.x + rect.width + RIGHT_MARGIN
                } else {
                    rect.x + rect.width - RIGHT_MARGIN
                },
                y: rect.y.unwrap_or(f64::NAN) + rect.height / 2.0,
                anchor: if outside { "start" } else { "end" },
                baseline: "middle",
                fill: fill.clone(),
                font_size: uniform,
            })
            .collect())
    } else {
        let candidates: Vec<f64> = valid
            .iter()
            .map(|(rect, label)| {
                let denom = utf16_len(label) * CHAR_WIDTH_FACTOR;
                let initial = if denom > 0.0 { rect.width / denom } else { 0.0 };
                let upper = if rect.y.is_some_and(f64::is_finite) {
                    (rect.height - Y_OFFSET).min(initial)
                } else {
                    0.0
                };
                shrink_font(initial, upper, |font| fits_in_bar(rect, label, font))
            })
            .collect();
        let uniform = js_floor(candidates.iter().copied().fold(f64::INFINITY, f64::min));
        Ok(valid
            .iter()
            .map(|(rect, label)| DataLabel {
                text: label.clone(),
                x: rect.x + rect.width / 2.0,
                y: rect.y.unwrap_or(f64::NAN) + if outside { -Y_OFFSET } else { Y_OFFSET },
                anchor: "middle",
                baseline: if outside { "auto" } else { "hanging" },
                fill: fill.clone(),
                font_size: uniform,
            })
            .collect())
    }
}

/// Decrements `font` in 1 px steps until `fits(font)` holds or `font <= 0.0`, jumping directly
/// near `upper` when `font` is huge or non-finite so large values cannot loop forever.
fn shrink_font(mut font: f64, upper: f64, fits: impl Fn(f64) -> bool) -> f64 {
    if !font.is_finite() {
        return if font.is_nan() { font } else { 0.0 };
    }
    if !fits(font) && font > 1000.0 {
        let target = if upper.is_finite() {
            upper.max(0.0)
        } else {
            0.0
        };
        if font - target > 2.0 {
            let steps = (font - target).floor() - 1.0;
            if steps > 0.0 {
                font -= steps;
            }
        }
    }
    for _ in 0..1024 {
        if fits(font) || font <= 0.0 {
            return font;
        }
        let next = font - 1.0;
        if !next.is_finite() || next == font {
            return 0.0;
        }
        font = next;
    }
    if fits(font) { font } else { 0.0 }
}

/// `fitsHorizontally`: the label fits in the bar, with a margin on its right.
fn fits_horizontally(rect: &RectElem, label: &str, font: f64) -> bool {
    let text_width = font * utf16_len(label) * CHAR_WIDTH_FACTOR;
    text_width <= rect.width - RIGHT_MARGIN
}

/// `fitsInBar`: the label fits in the bar, across and down.
fn fits_in_bar(rect: &RectElem, label: &str, font: f64) -> bool {
    let text_width = font * utf16_len(label) * CHAR_WIDTH_FACTOR;
    let center_x = rect.x + rect.width / 2.0;
    let left_edge = center_x - text_width / 2.0;
    let right_edge = center_x + text_width / 2.0;
    let horizontal_fits = left_edge >= rect.x && right_edge <= rect.x + rect.width;
    let top = rect.y.unwrap_or(f64::NAN);
    let vertical_fits = top + Y_OFFSET + font <= top + rect.height;
    horizontal_fits && vertical_fits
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

    #[test]
    fn shrink_font_handles_huge_and_non_finite_values() {
        let rect = RectElem {
            x: 0.0,
            y: Some(0.0),
            width: 100.0,
            height: 40.0,
            fill: "#000".to_owned(),
            stroke_fill: "#000".to_owned(),
            stroke_width: 1.0,
        };
        let huge = shrink_font(1e18, 25.0, |f| fits_horizontally(&rect, "12345", f));
        assert!(huge.is_finite() && huge <= 26.0);
        assert_eq!(shrink_font(f64::INFINITY, 25.0, |_| false), 0.0);
        // Empty label must not divide by zero to infinity and hang.
        let denom = utf16_len("") * CHAR_WIDTH_FACTOR;
        assert_eq!(denom, 0.0);
        let empty = shrink_font(0.0, 0.0, |f| fits_in_bar(&rect, "", f));
        assert_eq!(empty, 0.0);
    }
}
