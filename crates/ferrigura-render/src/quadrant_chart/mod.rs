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
use ferrigura_text::{EmbeddedFamily, FontStyle, FontWeight, Run, embed_runs};

use crate::RenderError;
use crate::a11y;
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
/// Returns an error if the default font cannot be read or subset.
pub fn render(
    input: &Context<'_, QuadrantChartDiagram, QuadrantChartConfig>,
) -> Result<String, RenderError> {
    render_with_design(input, false)
}

/// Render the default quadrant layout with inset panels and point labels.
///
/// # Errors
/// Returns an error when the chart font cannot be loaded or measured.
pub fn render_with_design(
    input: &Context<'_, QuadrantChartDiagram, QuadrantChartConfig>,
    design: bool,
) -> Result<String, RenderError> {
    let font_face = input
        .text_fonts()
        .face(FontWeight::Normal, FontStyle::Normal)?;
    let config = input.section;
    let tokens = input.theme.light;
    let theme = Theme::new(tokens);
    let mut chart = builder::build(config, input.diagram, &theme);
    if design {
        place_labels(&mut chart, &font_face)?;
    }

    // The groups of `g.main` (`quadrantRenderer.ts` 64-68), filled in the reference's order.
    let quadrants = quadrants_group(&chart.quadrants, &font_face, design);
    let border = border_group(&chart.borders);
    let data_points = data_points_group(&chart.points, &font_face, design);
    let labels = labels_group(&chart.axis_labels, &font_face);
    let title = title_group(chart.title.as_ref(), &font_face);

    // The fonts: every character the chart shows, in the sans face (regular).
    let drawn = drawn_text(&chart);
    let runs = [Run {
        text: &drawn,
        face: &font_face,
    }];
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
    // The diagram's own rules are none (`styles.ts` of the type is `() => ''`), so the sheet is
    // the base one.
    let style = base_style_sheet(
        input.id,
        input.theme,
        &font_family,
        &font_size,
        &families,
        "",
    );
    // The accessible texts keep the placeholders: the whole-SVG pass decodes them in `markup`.
    let title_text = &input.diagram.acc_title;
    let description = &input.diagram.acc_descr;
    let mut root = Element::new("svg").with("id", input.id);
    // `configureSvgSize(svg, height, width, useMaxWidth)` (`quadrantRenderer.ts` 49-52). The
    // reference's root takes the width first, then the namespace, then the other size attribute.
    let sizes = calculate_svg_size_attrs(
        config.chart_height,
        config.chart_width,
        config.use_max_width,
    );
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
            "0 0 {} {}",
            js_number(config.chart_width),
            js_number(config.chart_height)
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
fn drawn_text(chart: &Chart) -> String {
    let mut texts: Vec<&str> = Vec::new();
    for quadrant in &chart.quadrants {
        texts.push(&quadrant.text.text);
    }
    for label in &chart.axis_labels {
        texts.push(&label.text);
    }
    for point in &chart.points {
        texts.push(&point.text.text);
    }
    if let Some(title) = &chart.title {
        texts.push(&title.text);
    }
    texts.iter().map(|text| shown_text(text)).collect()
}

/// The markup of a text, as the reference's whole-SVG pass leaves it: the characters escaped as the
/// DOM serializes them, then the placeholders of `encodeEntities` decoded (`mermaidAPI.ts` 359).
fn markup(text: &str) -> String {
    entity_markup(text)
}

/// Keep the data coordinates fixed. Prefer a label below the mark, then above
/// or beside it when the label would run into the panel edge.
fn place_labels(chart: &mut Chart, face: &ferrigura_text::Face) -> Result<(), RenderError> {
    if let Some(title) = &mut chart.title {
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
    for point in &mut chart.points {
        let (Some(x), Some(y)) = (point.x, point.y) else {
            continue;
        };
        let Some(q) = chart.quadrants.iter().find(|q| {
            x >= q.x - 2.0
                && x <= q.x + q.width + 2.0
                && y >= q.y - 2.0
                && y <= q.y + q.height + 2.0
        }) else {
            continue;
        };
        let label = &mut point.text;
        let half = ferrigura_text::measure_box(face, &shown_text(&label.text), label.font_size)?
            .width()
            / 2.0;
        let h = label.font_size / 2.0;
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
                q.text.font_size + 20.0
            };
        let bottom = q.y + q.height - h - 7.0;
        let side = point.radius + half + 10.0;
        let choices = [
            (center, y + margin),
            (center, y - margin),
            (x + side, y),
            (x - side, y),
        ];
        let (tx, ty) = choices
            .into_iter()
            .find(|&(a, b)| {
                a >= left
                    && a <= right
                    && b >= top
                    && b <= bottom
                    && occupied.iter().all(|&(px, py, w, r)| {
                        (a - px).abs() >= half + w + 2.0 || (b - py).abs() >= h + r + 2.0
                    })
            })
            .unwrap_or((
                center,
                if y + margin > bottom {
                    y - margin
                } else {
                    y + margin
                },
            ));
        if check_collisions {
            occupied.push((tx, ty, half, h));
        }
        label.x = Some(tx);
        label.y = Some(ty);
        label.horizontal_pos = HorizontalPos::Middle;
    }
    Ok(())
}

/// `g.quadrants`: one `g.quadrant` per quadrant, with its rectangle and its label.
fn quadrants_group(quadrants: &[Quadrant], face: &ferrigura_text::Face, design: bool) -> Element {
    let mut group = Element::new("g").with("class", "quadrants");
    for quadrant in quadrants {
        group.push_child(
            Element::new("g")
                .with("class", "quadrant")
                .child(
                    (if design {
                        Element::new("rect")
                            .with("rx", "9")
                            .with("fill-opacity", "0.74")
                    } else {
                        Element::new("rect")
                    })
                    .with("x", js_number(quadrant.x))
                    .with("y", js_number(quadrant.y))
                    .with("width", js_number(quadrant.width))
                    .with("height", js_number(quadrant.height))
                    .with_optional("fill", quadrant.fill.as_deref()),
                )
                .child(if design {
                    text_element(&quadrant.text, face)
                        .with("font-weight", crate::svg::chart_emphasis(face))
                } else {
                    text_element(&quadrant.text, face)
                }),
        );
    }
    group
}

/// `g.border`: one `line` per border, with its stroke as a style.
fn border_group(borders: &[Line]) -> Element {
    let mut group = Element::new("g").with("class", "border");
    for line in borders {
        group.push_child(line_element(line));
    }
    group
}

/// A border line: its end points as attributes, and the stroke and its width as a `style`, which
/// the browser serializes (`quadrantRenderer.ts` 83-95; `d3` `style` sets a CSS declaration).
fn line_element(line: &Line) -> Element {
    let mut declarations = Vec::new();
    if let Some(stroke) = line.stroke.as_deref().and_then(css_color) {
        declarations.push(format!("stroke: {stroke};"));
    }
    declarations.push(format!("stroke-width: {};", js_number(line.stroke_width)));
    Element::new("line")
        .with("x1", js_number(line.x1))
        .with("y1", js_number(line.y1))
        .with("x2", js_number(line.x2))
        .with("y2", js_number(line.y2))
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
fn data_points_group(points: &[Point], face: &ferrigura_text::Face, design: bool) -> Element {
    let mut group = Element::new("g").with("class", "data-points");
    for point in points {
        let mut circle = Element::new("circle");
        // A coordinate the scale cannot read is `undefined`, and d3 removes the attribute.
        if let Some(x) = point.x {
            circle.set("cx", js_number(x));
        }
        if let Some(y) = point.y {
            circle.set("cy", js_number(y));
        }
        if design {
            group.push_child(
                circle
                    .clone()
                    .with("r", js_number(point.radius + 6.0))
                    .with_optional("fill", point.fill.as_deref())
                    .with("fill-opacity", "0.14"),
            );
        }
        circle.set("r", js_number(point.radius));
        circle.set_optional("fill", point.fill.as_deref());
        circle.set_optional("stroke", point.stroke_color.as_deref());
        circle.set("stroke-width", point.stroke_width.clone());
        group.push_child(
            Element::new("g")
                .with("class", "data-point")
                .child(circle)
                .child(text_element(&point.text, face)),
        );
    }
    group
}

/// `g.labels`: one `g.label` per axis text.
fn labels_group(labels: &[Text], face: &ferrigura_text::Face) -> Element {
    let mut group = Element::new("g").with("class", "labels");
    for label in labels {
        group.push_child(
            Element::new("g")
                .with("class", "label")
                .child(text_element(label, face)),
        );
    }
    group
}

/// `g.title`: the title's text, when the chart has a title.
fn title_group(title: Option<&Text>, face: &ferrigura_text::Face) -> Element {
    let mut group = Element::new("g").with("class", "title");
    if let Some(title) = title {
        group.push_child(text_element(title, face));
    }
    group
}

/// A text as `quadrantRenderer.ts` writes it: `x` and `y` at 0, then the fill, the font size, the
/// baseline, the anchor, and the transform, which places it (`getTransformation`).
fn text_element(text: &Text, face: &ferrigura_text::Face) -> Element {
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
        js_number(text.rotation)
    );
    Element::new("text")
        .with("x", "0")
        .with("y", "0")
        .with_optional("fill", text.fill.as_deref())
        .with("font-size", js_number(text.font_size))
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
            self.set(name, value);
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
