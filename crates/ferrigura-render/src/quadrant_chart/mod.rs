//! The quadrant chart diagram: `quadrantRenderer.ts` of the reference (`draw`), over the chart
//! builder in [`builder`]. The quirks of the reference, the parser and the model are in
//! `docs/diagrams/quadrant.md`.
//!
//! The reference's `draw` writes the root `svg`, then five groups in `g.main`, in this order:
//! `quadrants`, `border`, `data-points`, `labels` and `title`, each created even when empty. The
//! attributes of each element are the ones the reference's d3 calls set, and the values are
//! written as JavaScript writes them (`common::d3::js_number`), so a coordinate has the same last
//! digit.
//!
//! The reference's quirks are reproduced where the reference writes them: a coordinate the scale
//! cannot read drops the `cx` or `cy` attribute and writes `undefined` or `NaN` in a transform.
//! A point's default fill is the theme's `quadrantPointFill`, which the redux themes
//! give as `hsl(240, 90%, NaN%)`; that value is copied, not corrected.

pub mod builder;

use ferrigura_model::config::QuadrantChartConfig;
use ferrigura_model::quadrant_chart::QuadrantChartDiagram;
use ferrigura_model::value::NumberText;
use ferrigura_text::{EmbeddedFamily, FontStyle, FontWeight, Run, embed_runs};

use crate::RenderError;
use crate::a11y;
use crate::chart_label::{ChartLabel, TextAnchor, collapsed, emphasis_face};
use crate::common::d3::js_number;
use crate::common::style::base_style_sheet;
use crate::common::viewbox::calculate_svg_size_attrs;
use crate::common::{Element, shown_text};
use crate::context::Context;
use crate::svg::entity_markup;
use builder::{Chart, HorizontalPos, Line, Point, Quadrant, Text, Theme, VerticalPos};

/// The XML namespace of the root element.
const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// Renders the diagram to an SVG document.
///
/// # Errors
///
/// Returns an error if the default font cannot be read, measured, or subset.
pub fn render(
    input: &Context<'_, QuadrantChartDiagram, QuadrantChartConfig>,
) -> Result<String, RenderError> {
    let font_face = input
        .text_fonts()
        .face(FontWeight::Normal, FontStyle::Normal)?;
    let config = input.section;
    let tokens = input.theme.light;
    let theme = Theme::new(tokens);
    let mut chart = builder::build(config, input.diagram, &theme);
    let rich = Rich::read(&input.text_fonts(), &chart, input, &font_face)?;
    place_labels(&mut chart, &font_face, &rich)?;

    // The groups of `g.main` (`quadrantRenderer.ts` 64-68), filled in the reference's order.
    let quadrants = quadrants_group(&chart.quadrants, &font_face, &rich.quadrants);
    let adaptive = input.theme.dark.is_some();
    let border = border_group(&chart.borders, adaptive);
    let data_points = data_points_group(
        &chart.points,
        &font_face,
        &rich.points,
        adaptive.then_some(input.diagram),
    );
    let labels = labels_group(&chart.axis_labels, &font_face, &rich.axis, adaptive);
    let title = title_group(chart.title.as_ref(), &font_face, rich.title.as_ref());

    // The fonts: every character the chart shows, in the sans face (regular); the labels of
    // several lines or styled runs in their own faces, and the quadrants' names, drawn at weight
    // 600, in the semibold face.
    let drawn = drawn_text(&chart, &rich);
    let emphasized: String = chart
        .quadrants
        .iter()
        .zip(&rich.quadrants)
        .filter(|(_, rich)| rich.is_none())
        .map(|(quadrant, _)| shown_text(&quadrant.text.text))
        .chain(
            chart
                .title
                .iter()
                .filter(|_| rich.title.is_none())
                .map(|title| shown_text(&title.text)),
        )
        .collect();
    let mut runs = vec![Run {
        text: &drawn,
        face: &font_face,
    }];
    runs.extend(rich.all().flat_map(ChartLabel::text_runs));
    if !emphasized.is_empty() {
        let face = emphasis_face(&font_face);
        runs.push(Run {
            text: &emphasized,
            face,
        });
    }
    let families: Vec<EmbeddedFamily> = embed_runs(&runs)?;
    let font_family = font_face.css_reference().unwrap_or_else(|| {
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
    let rules = input.theme.dark.map_or_else(String::new, |dark| {
        adaptive_rules(input.id, &theme, &Theme::new(dark))
    });
    let style = base_style_sheet(
        input.id,
        input.theme,
        &font_family,
        &font_size,
        &families,
        &rules,
    );
    // The accessible texts keep the placeholders: the whole-SVG pass decodes them in `markup`.
    let title_text = &input.diagram.acc_title;
    let description = &input.diagram.acc_descr;
    let mut root = Element::new("svg").with("id", input.id.to_owned());
    // The quadrants keep their size; the view box grows by what a text adds past the chart's edges
    // (D225), and the drawing with it.
    let (left, top, right, bottom) =
        rich.bounds(&chart, &font_face, config.chart_width, config.chart_height)?;
    // `configureSvgSize(svg, height, width, useMaxWidth)` (`quadrantRenderer.ts` 49-52). The
    // reference's root takes the width first, then the namespace, then the other size attribute.
    let sizes = calculate_svg_size_attrs(bottom - top, right - left, config.use_max_width);
    for (name, value) in sizes.iter().filter(|(name, _)| *name == "width") {
        root.set(*name, value.clone());
    }
    root.set("xmlns", SVG_NAMESPACE);
    for (name, value) in sizes.into_iter().filter(|(name, _)| *name != "width") {
        root.set(name, value);
    }
    root.set(
        "viewBox",
        format!(
            "{} {} {} {}",
            NumberText(left),
            NumberText(top),
            NumberText(right - left),
            NumberText(bottom - top)
        ),
    );
    root.set("role", a11y::SVG_ROLE);
    root.set("aria-roledescription", "quadrantChart");
    if !description.is_empty() {
        root.set("aria-describedby", a11y::description_id(input.id));
    }
    if !title_text.is_empty() {
        root.set("aria-labelledby", a11y::title_id(input.id));
        root.push_child(
            Element::new("title")
                .with("id", a11y::title_id(input.id))
                .raw_text(markup(title_text)),
        );
    }
    if !description.is_empty() {
        root.push_child(
            Element::new("desc")
                .with("id", a11y::description_id(input.id))
                .raw_text(markup(description)),
        );
    }
    root.push_child(Element::new("style").raw_text(style));
    // The empty group `mermaidAPI` appends before the renderer draws (`mermaidAPI.ts:419`).
    root.push_child(Element::new("g"));
    root.push_child(
        Element::new("g")
            .with("class", "main")
            .child(quadrants)
            .child(border)
            .child(data_points)
            .child(labels)
            .child(title),
    );
    Ok(root.render())
}

/// The characters every element of the chart shows, for the font subset. The subset takes the
/// characters the reader sees (`'` and `"` among them), not the markup they are written as.
fn drawn_text(chart: &Chart, rich: &Rich) -> String {
    let mut texts: Vec<&str> = Vec::new();
    for (quadrant, rich) in chart.quadrants.iter().zip(&rich.quadrants) {
        if rich.is_none() {
            texts.push(&quadrant.text.text);
        }
    }
    for (label, rich) in chart.axis_labels.iter().zip(&rich.axis) {
        if rich.is_none() {
            texts.push(&label.text);
        }
    }
    for (point, rich) in chart.points.iter().zip(&rich.points) {
        if rich.is_none() {
            texts.push(&point.text.text);
        }
    }
    if let Some(title) = &chart.title
        && rich.title.is_none()
    {
        texts.push(&title.text);
    }
    texts.iter().map(|text| shown_text(text)).collect()
}

/// The labels Mermaid 13 draws on several lines or with styled runs (D225): a written `\n` or
/// `<br>` breaks the line, the drawn tags style their runs, and a text written as a markdown
/// string, or any text under `markdownAlwaysOn`, is Markdown. An axis or quadrant text also wraps
/// at its [`Text::wrap_width`]. `None` for a label of one plain line, which the chart draws as
/// 12.4.1 did.
struct Rich {
    title: Option<ChartLabel>,
    quadrants: Vec<Option<ChartLabel>>,
    axis: Vec<Option<ChartLabel>>,
    points: Vec<Option<ChartLabel>>,
}

impl Rich {
    fn read(
        fonts: &crate::fonts::FontContext,
        chart: &Chart,
        input: &Context<'_, QuadrantChartDiagram, QuadrantChartConfig>,
        face: &ferrigura_text::Face,
    ) -> Result<Self, RenderError> {
        let always_on = input.globals.markdown_always_on(None, false);
        let marked = &input.diagram.markdown_texts;
        let emphasis =
            (crate::svg::chart_emphasis(face) == "600").then_some(FontWeight::Number(600));
        let read =
            |text: &Text, weight: Option<FontWeight>| -> Result<Option<ChartLabel>, RenderError> {
                if text.text.is_empty() {
                    return Ok(None);
                }
                let markdown = always_on || marked.contains(&text.text);
                ChartLabel::read_wrapped(
                    fonts,
                    &text.text,
                    text.font_size,
                    markdown,
                    weight,
                    FontStyle::Normal,
                    text.wrap_width,
                )
            };
        Ok(Self {
            title: match &chart.title {
                Some(title) => read(title, emphasis)?,
                None => None,
            },
            quadrants: chart
                .quadrants
                .iter()
                .map(|quadrant| read(&quadrant.text, emphasis))
                .collect::<Result<_, _>>()?,
            axis: chart
                .axis_labels
                .iter()
                .map(|label| read(label, None))
                .collect::<Result<_, _>>()?,
            points: chart
                .points
                .iter()
                .map(|point| read(&point.text, None))
                .collect::<Result<_, _>>()?,
        })
    }

    fn all(&self) -> impl Iterator<Item = &ChartLabel> {
        self.title
            .iter()
            .chain(self.quadrants.iter().flatten())
            .chain(self.axis.iter().flatten())
            .chain(self.points.iter().flatten())
    }

    /// The left, top, right and bottom of the view box: the chart, grown to whole pixels where a
    /// text reaches past it. The label of a point outside the chart does not count, since the
    /// point itself is out of view.
    fn bounds(
        &self,
        chart: &Chart,
        face: &ferrigura_text::Face,
        width: f64,
        height: f64,
    ) -> Result<(f64, f64, f64, f64), RenderError> {
        let (mut left, mut top, mut right, mut bottom) = (0.0_f64, 0.0_f64, width, height);
        let on_chart = |point: &Point| {
            point.x.is_some_and(|x| (0.0..=width).contains(&x))
                && point.y.is_some_and(|y| (0.0..=height).contains(&y))
        };
        let texts = chart
            .title
            .iter()
            .map(|title| (title, &self.title))
            .chain(chart.axis_labels.iter().zip(&self.axis))
            .chain(
                chart
                    .quadrants
                    .iter()
                    .map(|quadrant| &quadrant.text)
                    .zip(&self.quadrants),
            )
            .chain(
                chart
                    .points
                    .iter()
                    .zip(&self.points)
                    .filter(|(point, _)| on_chart(point))
                    .map(|(point, rich)| (&point.text, rich)),
            );
        for (text, rich) in texts {
            let (Some(x), Some(y)) = (text.x, text.y) else {
                continue;
            };
            let (length, (above, below)) = match rich {
                Some(rich) => (rich.width(), across(text, rich)),
                None if text.text.is_empty() => continue,
                None => {
                    let length = plain_width(face, text)?;
                    let across = match text.horizontal_pos {
                        HorizontalPos::Top => (0.0, text.font_size),
                        HorizontalPos::Middle => (-text.font_size / 2.0, text.font_size / 2.0),
                    };
                    (length, across)
                }
            };
            let (from, to) = match text.vertical_pos {
                VerticalPos::Left => (0.0, length),
                VerticalPos::Center => (-length / 2.0, length / 2.0),
            };
            // Turned a quarter to the left, the text runs up the page and its down is the page's
            // right.
            let (x_from, x_to, y_from, y_to) = if text.rotation == 0.0 {
                (from, to, above, below)
            } else {
                (above, below, -to, -from)
            };
            left = left.min((x + x_from).floor());
            right = right.max((x + x_to).ceil());
            top = top.min((y + y_from).floor());
            bottom = bottom.max((y + y_to).ceil());
        }
        Ok((left, top, right, bottom))
    }
}

/// The width of a text of one plain line, with its white space collapsed as SVG draws it.
fn plain_width(face: &ferrigura_text::Face, text: &Text) -> Result<f64, RenderError> {
    let shown = collapsed(&shown_text(&text.text));
    Ok(ferrigura_text::measure_box(face, &shown, text.font_size)?.width())
}

/// Where the first line of a label sits from its point, across the text: the label's lines grow
/// up from it, down from it, or about it.
fn first_line(text: &Text, rich: &ChartLabel) -> f64 {
    match text.horizontal_pos {
        HorizontalPos::Top if text.grows_up => -rich.extra_height(),
        HorizontalPos::Top => 0.0,
        HorizontalPos::Middle => -rich.extra_height() / 2.0,
    }
}

/// How far a label reaches across its text from its point, above and below.
fn across(text: &Text, rich: &ChartLabel) -> (f64, f64) {
    let first = first_line(text, rich);
    let block = rich.height();
    match text.horizontal_pos {
        HorizontalPos::Top => (first, first + block),
        HorizontalPos::Middle => (-block / 2.0, block / 2.0),
    }
}

/// The markup of a text, as the reference's whole-SVG pass leaves it: the characters escaped as the
/// DOM serializes them, then the placeholders of `encodeEntities` decoded (`mermaidAPI.ts` 359).
fn markup(text: &str) -> String {
    entity_markup(text)
}

/// Keep the data coordinates fixed. Prefer a label below the mark, then above
/// or beside it when the label would run into the panel edge.
fn place_labels(
    chart: &mut Chart,
    face: &ferrigura_text::Face,
    rich: &Rich,
) -> Result<(), RenderError> {
    // The lines of an x-axis text above the quadrants grow up, so the title makes room for them.
    let lift = chart
        .axis_labels
        .iter()
        .zip(&rich.axis)
        .filter(|(label, _)| label.rotation == 0.0 && label.grows_up)
        .filter_map(|(_, rich)| rich.as_ref())
        .map(ChartLabel::extra_height)
        .fold(0.0, f64::max);
    if let Some(title) = &mut chart.title {
        title.y = title.y.map(|y| y - lift);
        title.x = Some(8.0);
        title.vertical_pos = VerticalPos::Left;
    }
    for q in &mut chart.quadrants {
        q.x += 2.0;
        q.y += 2.0;
        q.width = (q.width - 4.0).max(0.0);
        q.height = (q.height - 4.0).max(0.0);
        if !chart.points.is_empty() {
            q.text.y = Some(q.y + 14.0);
        }
    }
    // Half the width, the top and the bottom of each quadrant's own text.
    let headings = chart
        .quadrants
        .iter()
        .zip(&rich.quadrants)
        .map(|(q, rich)| {
            let text = &q.text;
            let (width, height) = match rich {
                Some(rich) => (rich.width(), rich.height()),
                None if text.text.is_empty() => return Ok(None),
                None => (plain_width(face, text)?, text.font_size),
            };
            Ok(text.y.map(|top| (width / 2.0, top, top + height)))
        })
        .collect::<Result<Vec<_>, RenderError>>()?;
    // Bound the search on large inputs. A crowded label can use a side
    // position, but the marker always stays at the original data coordinate.
    let mut occupied = Vec::new();
    let check_collisions = chart.points.len() <= 512;
    if check_collisions {
        for p in &chart.points {
            if let (Some(x), Some(y)) = (p.x, p.y) {
                occupied.push((x, y, p.radius + 4.0, p.radius + 4.0));
            }
        }
    }
    for (point, label_rich) in chart.points.iter_mut().zip(&rich.points) {
        let (Some(x), Some(y)) = (point.x, point.y) else {
            continue;
        };
        let Some((index, q)) = chart.quadrants.iter().enumerate().find(|(_, q)| {
            x >= q.x - 2.0
                && x <= q.x + q.width + 2.0
                && y >= q.y - 2.0
                && y <= q.y + q.height + 2.0
        }) else {
            continue;
        };
        let label = &mut point.text;
        let half = match label_rich {
            Some(rich) => rich.width() / 2.0,
            None => plain_width(face, label)? / 2.0,
        };
        let h = match label_rich {
            Some(rich) => (label.font_size + rich.extra_height()) / 2.0,
            None => label.font_size / 2.0,
        };
        let margin = point.radius + 10.0 + h;
        let left = q.x + half + 6.0;
        let right = q.x + q.width - half - 6.0;
        let center = if left <= right {
            x.clamp(left, right)
        } else {
            q.x + q.width / 2.0
        };
        let top = q.y
            + h
            + if q.text.text.is_empty() {
                6.0
            } else {
                q.text.font_size
                    + 20.0
                    + rich.quadrants[index]
                        .as_ref()
                        .map_or(0.0, ChartLabel::extra_height)
            };
        let bottom = q.y + q.height - h - 7.0;
        let side = point.radius + half + 10.0;
        let in_heading = |(a, b): (f64, f64)| {
            headings[index].is_some_and(|(half_heading, from, to)| {
                (a - (q.x + q.width / 2.0)).abs() < half + half_heading
                    && b - h < to
                    && b + h > from
            })
        };
        let fits = |(a, b): (f64, f64)| a >= left && a <= right && b >= top && b <= bottom;
        // The place of a label no side has room for: below the marker, or above it at the bottom.
        let crowded = (
            center,
            if y + margin > bottom {
                y - margin
            } else {
                y + margin
            },
        );
        let choices = [
            (center, y + margin),
            (center, y - margin),
            (x + side, y),
            (x - side, y),
        ];
        // The room below the quadrant's text, for a label that would run into that text: right below
        // it, beside the marker, or squeezed under the marker.
        let below_heading = if in_heading(crowded) && top <= bottom {
            let beside = y.clamp(top, bottom);
            vec![
                (center, top),
                (x + side, beside),
                (x - side, beside),
                (center, (y + margin).min(bottom)),
            ]
        } else {
            Vec::new()
        };
        let off_marker = |(a, b): (f64, f64)| {
            (a - x).abs() >= half + point.radius + 2.0 || (b - y).abs() >= h + point.radius + 2.0
        };
        let (tx, ty) = choices
            .iter()
            .chain(&below_heading)
            .copied()
            .find(|&(a, b)| {
                // `occupied` is empty in a chart of many points, whose labels still keep off their
                // own markers.
                fits((a, b))
                    && off_marker((a, b))
                    && occupied.iter().all(|&(px, py, w, r)| {
                        (a - px).abs() >= half + w + 2.0 || (b - py).abs() >= h + r + 2.0
                    })
            })
            .or_else(|| {
                // Among other labels, a place that is clear of the text and the point's own marker.
                // A label wider than the quadrant is centered in it.
                below_heading.iter().copied().find(|&(a, b)| {
                    (fits((a, b)) || (left > right && a == center)) && off_marker((a, b))
                })
            })
            .unwrap_or(crowded);
        if check_collisions {
            occupied.push((tx, ty, half, h));
        }
        label.x = Some(tx);
        label.y = Some(ty);
        label.horizontal_pos = HorizontalPos::Middle;
    }
    Ok(())
}

fn adaptive_rules(id: &str, light: &Theme, dark: &Theme) -> String {
    let mut css = crate::common::style::ChartColors::new(id);
    let mut paint = |selector: &str, prop, a: &Option<String>, b: &Option<String>| {
        if let (Some(a), Some(b)) = (a, b) {
            css.paint(selector, prop, a, b);
        }
    };
    for i in 0..4 {
        let panel = format!(".quadrant:nth-child({})", i + 1);
        paint(
            &format!("{panel} rect"),
            "fill",
            &light.quadrant_fills[i],
            &dark.quadrant_fills[i],
        );
        paint(
            &format!("{panel} text"),
            "fill",
            &light.quadrant_text_fills[i],
            &dark.quadrant_text_fills[i],
        );
    }
    paint(".title text", "fill", &light.title_fill, &dark.title_fill);
    paint(
        ".labels .x-label text",
        "fill",
        &light.x_axis_text_fill,
        &dark.x_axis_text_fill,
    );
    paint(
        ".labels .y-label text",
        "fill",
        &light.y_axis_text_fill,
        &dark.y_axis_text_fill,
    );
    paint(
        ".data-point text",
        "fill",
        &light.point_text_fill,
        &dark.point_text_fill,
    );
    paint(
        ".data-points circle:not([data-custom-fill])",
        "fill",
        &light.point_fill,
        &dark.point_fill,
    );
    paint(
        ".data-point circle:not([data-custom-stroke])",
        "stroke",
        &light.point_fill,
        &dark.point_fill,
    );
    paint(
        ".border line:nth-child(-n+4)",
        "stroke",
        &light.external_border_fill,
        &dark.external_border_fill,
    );
    paint(
        ".border line:nth-child(n+5)",
        "stroke",
        &light.internal_border_fill,
        &dark.internal_border_fill,
    );
    css.finish()
}

/// `g.quadrants`: one `g.quadrant` per quadrant, with its rectangle and its label.
fn quadrants_group(
    quadrants: &[Quadrant],
    face: &ferrigura_text::Face,
    rich: &[Option<ChartLabel>],
) -> Element {
    let mut group = Element::new("g").with("class", "quadrants");
    for (quadrant, rich) in quadrants.iter().zip(rich) {
        group.push_child(
            Element::new("g")
                .with("class", "quadrant")
                .child(
                    Element::new("rect")
                        .with("rx", "9")
                        .with("fill-opacity", "0.74")
                        .with_num("x", quadrant.x)
                        .with_num("y", quadrant.y)
                        .with_num("width", quadrant.width)
                        .with_num("height", quadrant.height)
                        .with_optional("fill", quadrant.fill.as_deref()),
                )
                .child(
                    text_element(&quadrant.text, face, rich.as_ref())
                        .with("font-weight", crate::svg::chart_emphasis(face)),
                ),
        );
    }
    group
}

/// `g.border`: one `line` per border, with its stroke as a style.
fn border_group(borders: &[Line], adaptive: bool) -> Element {
    let mut group = Element::new("g").with("class", "border");
    for line in borders {
        group.push_child(line_element(line, adaptive));
    }
    group
}

/// A border line: its end points as attributes, and the stroke and its width as a `style`, which
/// the browser serializes (`quadrantRenderer.ts` 83-95; `d3` `style` sets a CSS declaration).
fn line_element(line: &Line, adaptive: bool) -> Element {
    let mut element = Element::new("line");
    let mut declarations = Vec::new();
    if let Some(stroke) = line.stroke.as_deref().and_then(css_color) {
        if adaptive {
            element.set("stroke", stroke);
        } else {
            declarations.push(format!("stroke: {stroke};"));
        }
    }
    declarations.push(format!("stroke-width: {};", NumberText(line.stroke_width)));
    element
        .with_num("x1", line.x1)
        .with_num("y1", line.y1)
        .with_num("x2", line.x2)
        .with_num("y2", line.y2)
        .with("style", declarations.join(" "))
}

/// The color of a `style` declaration as the browser serializes it, or `None` when the browser
/// drops the declaration (an invalid color, such as an `hsl()` with a `NaN` component). A hex
/// color (`#rgb` or `#rrggbb`) becomes `rgb(r, g, b)`, and an `hsl()` color is converted the way
/// Blink does it, in single precision: the lightness of the redux themes' border,
/// `9.2156862745%`, is 23.5 in single precision and so reads as 24 (`rgb(24, 24, 24)`), where
/// double precision reads 23. Any other value is written as it is.
fn css_color(value: &str) -> Option<String> {
    if let Some(digits) = value.strip_prefix('#') {
        if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(value.to_owned());
        }
        let nibbles: Vec<u32> = digits.chars().filter_map(|c| c.to_digit(16)).collect();
        let rgb: Vec<u32> = match nibbles.len() {
            3 => nibbles.iter().map(|nibble| nibble * 17).collect(),
            6 => nibbles
                .chunks(2)
                .map(|pair| pair[0] * 16 + pair[1])
                .collect(),
            _ => return Some(value.to_owned()),
        };
        return Some(format!("rgb({}, {}, {})", rgb[0], rgb[1], rgb[2]));
    }
    if let Some(arguments) = value
        .strip_prefix("hsl(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let parts: Vec<&str> = arguments.split(',').map(str::trim).collect();
        let numbers: Option<Vec<f64>> = parts
            .iter()
            .map(|part| {
                let number = part.strip_suffix('%').unwrap_or(part).parse::<f64>().ok()?;
                number.is_finite().then_some(number)
            })
            .collect();
        return match numbers.as_deref() {
            Some([hue, saturation, lightness]) => {
                // The fractions are computed in double precision and then rounded to single.
                let [r, g, b] = hsl_to_rgb(
                    (hue / 360.0) as f32,
                    (saturation / 100.0) as f32,
                    (lightness / 100.0) as f32,
                );
                Some(format!(
                    "rgb({}, {}, {})",
                    channel(r),
                    channel(g),
                    channel(b)
                ))
            }
            _ => None,
        };
    }
    Some(value.to_owned())
}

/// `HSLToRGB` of Blink, in single precision: the hue, the saturation and the lightness as fractions
/// of a turn and of one.
fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    if saturation == 0.0 {
        return [lightness, lightness, lightness];
    }
    let temp2 = if lightness < 0.5 {
        lightness * (1.0 + saturation)
    } else {
        lightness + saturation - lightness * saturation
    };
    let temp1 = 2.0 * lightness - temp2;
    let channel_of = |hue: f32| {
        let mut hue = hue;
        if hue < 0.0 {
            hue += 1.0;
        }
        if hue > 1.0 {
            hue -= 1.0;
        }
        if 6.0 * hue < 1.0 {
            temp1 + (temp2 - temp1) * 6.0 * hue
        } else if 2.0 * hue < 1.0 {
            temp2
        } else if 3.0 * hue < 2.0 {
            temp1 + (temp2 - temp1) * (2.0 / 3.0 - hue) * 6.0
        } else {
            temp1
        }
    };
    [
        channel_of(hue + 1.0 / 3.0),
        channel_of(hue),
        channel_of(hue - 1.0 / 3.0),
    ]
}

/// A channel of 0 to 1 as an 8-bit value, rounded half away from zero and clamped.
fn channel(value: f32) -> u32 {
    (value * 255.0).round().clamp(0.0, 255.0) as u32
}

/// `g.data-points`: one `g.data-point` per point, with its circle and its label.
fn data_points_group(
    points: &[Point],
    face: &ferrigura_text::Face,
    rich: &[Option<ChartLabel>],
    adaptive: Option<&QuadrantChartDiagram>,
) -> Element {
    let mut group = Element::new("g").with("class", "data-points");
    for (index, (point, rich)) in points.iter().zip(rich).enumerate() {
        let custom = adaptive.map(|data| builder::point_style(data, &data.points[index]));
        let mut circle = Element::new("circle");
        if custom.as_ref().is_some_and(|s| s.color.is_some()) {
            circle.set("data-custom-fill", "");
        }
        // A coordinate the scale cannot read is `undefined`, and d3 removes the attribute.
        if let Some(x) = point.x {
            circle.set_num("cx", x);
        }
        if let Some(y) = point.y {
            circle.set_num("cy", y);
        }
        group.push_child(
            circle
                .clone()
                .with_num("r", point.radius + 6.0)
                .with_optional("fill", point.fill.as_deref())
                .with("fill-opacity", "0.14"),
        );
        if custom.as_ref().is_some_and(|s| s.stroke_color.is_some()) {
            circle.set("data-custom-stroke", "");
        }
        circle.set_num("r", point.radius);
        circle.set_optional("fill", point.fill.as_deref());
        circle.set_optional("stroke", point.stroke_color.as_deref());
        circle.set("stroke-width", point.stroke_width.clone());
        group.push_child(
            Element::new("g")
                .with("class", "data-point")
                .child(circle)
                .child(text_element(&point.text, face, rich.as_ref())),
        );
    }
    group
}

/// `g.labels`: one `g.label` per axis text.
fn labels_group(
    labels: &[Text],
    face: &ferrigura_text::Face,
    rich: &[Option<ChartLabel>],
    adaptive: bool,
) -> Element {
    let mut group = Element::new("g").with("class", "labels");
    for (label, rich) in labels.iter().zip(rich) {
        let class = if !adaptive {
            "label"
        } else if label.rotation == 0.0 {
            "label x-label"
        } else {
            "label y-label"
        };
        group.push_child(Element::new("g").with("class", class).child(text_element(
            label,
            face,
            rich.as_ref(),
        )));
    }
    group
}

/// `g.title`: the title's text, when the chart has a title.
fn title_group(
    title: Option<&Text>,
    face: &ferrigura_text::Face,
    rich: Option<&ChartLabel>,
) -> Element {
    let mut group = Element::new("g").with("class", "title");
    if let Some(title) = title {
        group.push_child(
            text_element(title, face, rich).with("font-weight", crate::svg::chart_emphasis(face)),
        );
    }
    group
}

/// A text as `quadrantRenderer.ts` writes it: `x` and `y` at 0, then the fill, the font size, the
/// baseline, the anchor, and the transform, which places it (`getTransformation`). A label of
/// several lines or styled runs keeps the baseline and places its lines from the first
/// ([`first_line`]).
fn text_element(text: &Text, face: &ferrigura_text::Face, rich: Option<&ChartLabel>) -> Element {
    let anchor = match text.vertical_pos {
        VerticalPos::Left => "start",
        VerticalPos::Center => "middle",
    };
    let baseline = match text.horizontal_pos {
        HorizontalPos::Top => "hanging",
        HorizontalPos::Middle => "middle",
    };
    // `translate(${x}, ${y}) rotate(${rotation || 0})`: an `undefined` coordinate is the word.
    let transform = format!(
        "translate({}, {}) rotate({})",
        optional_number(text.x),
        optional_number(text.y),
        NumberText(text.rotation)
    );
    if let Some(rich) = rich {
        let lines_anchor = match text.vertical_pos {
            VerticalPos::Left => TextAnchor::Start,
            VerticalPos::Center => TextAnchor::Middle,
        };
        let mut lines = String::new();
        rich.write_lines(&mut lines, lines_anchor, 0.0, first_line(text, rich));
        return Element::new("text")
            .with_optional("fill", text.fill.as_deref())
            .with_num("font-size", text.font_size)
            .with("dominant-baseline", baseline)
            .with("text-anchor", "start")
            .with("style", "text-anchor:start")
            .with("transform", transform)
            .raw_text(lines);
    }
    Element::new("text")
        .with("x", "0")
        .with("y", "0")
        .with_optional("fill", text.fill.as_deref())
        .with_num("font-size", text.font_size)
        .with("dominant-baseline", baseline)
        .with("text-anchor", anchor)
        .with("transform", transform)
        .raw_text(crate::svg::label_markup(&text.text, face))
}

/// An attribute that is set only when its value is there: d3 removes an attribute given
/// `undefined`, and a theme that gives no color gives none.
trait OptionalAttribute {
    fn with_optional(self, name: &'static str, value: Option<&str>) -> Self;
    fn set_optional(&mut self, name: &'static str, value: Option<&str>);
}

impl OptionalAttribute for Element {
    fn with_optional(mut self, name: &'static str, value: Option<&str>) -> Self {
        self.set_optional(name, value);
        self
    }

    fn set_optional(&mut self, name: &'static str, value: Option<&str>) {
        if let Some(value) = value {
            self.set(name, value.to_owned());
        }
    }
}

/// A coordinate as a JavaScript template string writes it: the number, or `undefined`.
fn optional_number(value: Option<f64>) -> String {
    value.map_or_else(|| "undefined".to_owned(), js_number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hex_color_is_written_as_the_browser_writes_it_in_a_style() {
        assert_eq!(css_color("#181818").as_deref(), Some("rgb(24, 24, 24)"));
        assert_eq!(css_color("#abc").as_deref(), Some("rgb(170, 187, 204)"));
        assert_eq!(css_color("#FF0000").as_deref(), Some("rgb(255, 0, 0)"));
    }

    #[test]
    fn an_hsl_color_is_converted_in_single_precision() {
        // The redux border `hsl(247.5, 0%, 9.2156862745%)` reads as 24 in Chromium's style.
        assert_eq!(
            css_color("hsl(247.5, 0%, 9.2156862745%)").as_deref(),
            Some("rgb(24, 24, 24)")
        );
        assert_eq!(
            css_color("hsl(0, 100%, 50%)").as_deref(),
            Some("rgb(255, 0, 0)")
        );
    }

    #[test]
    fn a_color_the_browser_drops_is_not_written() {
        // The point fill of the redux themes is `hsl(240, 90%, NaN%)`: an invalid style value.
        assert_eq!(css_color("hsl(240, 90%, NaN%)"), None);
    }

    #[test]
    fn a_color_that_is_not_hex_or_hsl_is_written_as_it_is() {
        assert_eq!(css_color("red").as_deref(), Some("red"));
        assert_eq!(css_color("#12").as_deref(), Some("#12"));
    }

    #[test]
    fn an_undefined_coordinate_is_written_as_the_word() {
        assert_eq!(optional_number(None), "undefined");
        assert_eq!(optional_number(Some(f64::NAN)), "NaN");
        assert_eq!(optional_number(Some(0.5)), "0.5");
    }
}
