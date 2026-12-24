//! The pie diagram: a port of `packages/mermaid/src/diagrams/pie/pieRenderer.ts` and
//! `pieStyles.ts`. The layout follows the reference step by step, so that the geometry can be
//! compared with it (`tools/port/`); the text widths come from `ferrigura-text`, where the reference
//! measures the DOM.
//!
//! The colors follow decision 0011: every color is a CSS custom property, declared on
//! the diagram's own id, and every element that has a color also carries its concrete value as a
//! presentation attribute, so a viewer without custom properties still draws the colors. No color
//! is set inline. Every selector starts with the diagram's id, so the diagram does not reach other
//! diagrams or the page around it.

use std::f64::consts::PI;
use std::fmt::Write as _;

use ferrigura_jsmath::{cos, sin, sin_cos};
use ferrigura_model::config::PieDiagramConfig;
use ferrigura_model::pie::{PieDiagram, PieSection};
use ferrigura_model::theme::{ThemeTokens, Token};
use ferrigura_syntax::label::quoted_markdown;
use ferrigura_text::{
    EmbeddedFamily, FontStyle, FontWeight, Run, embed_runs, layout_width, measure, measure_box,
};

use crate::RenderError;
use crate::a11y;
use crate::chart_label::{ChartLabel, TextAnchor, emphasis_face};
use crate::context::{Context, ThemeView};
use crate::svg::{
    arc_path, escape_css_tail_in_place, escape_into, font_faces_capacity, font_faces_css_into,
    label_text_into, number, push_number,
};

const MARGIN: f64 = 40.0;
const LEGEND_RECT_SIZE: f64 = 18.0;
const LEGEND_SPACING: f64 = 4.0;
const HEIGHT: f64 = 450.0;
const PIE_WIDTH: f64 = HEIGHT;

/// The number of slice colors: the reference's `myGeneratedColors` has twelve, and a slice takes
/// the color of its position among all the sections, wrapping around.
const SLICE_COLORS: usize = 12;

/// One slice of the pie: its section and its position among the sections, and its start and end angles.
struct Slice<'a> {
    section: &'a PieSection,
    index: usize,
    start: f64,
    end: f64,
}

/// Renders a pie diagram as an SVG document. The context carries the pie section of the configuration
/// as its section, and the theme's tokens.
///
/// # Errors
///
/// Returns an error if a default font cannot be read or subset.
pub fn render(input: &Context<'_, PieDiagram, PieDiagramConfig>) -> Result<String, RenderError> {
    render_with_animation(input, None)
}

/// Renders a pie with optional, independently eased clockwise sector reveals.
///
/// # Errors
/// Returns the errors of [`render`], or an option error if the speed overflows the timing.
pub fn render_with_animation(
    input: &Context<'_, PieDiagram, PieDiagramConfig>,
    animation: Option<crate::animation::Animation>,
) -> Result<String, RenderError> {
    render_with_ring(input, animation, false)
}

/// Draw a ring with a measured legend for the default right-hand layout.
///
/// # Errors
/// Returns a font or animation error if the drawing cannot be completed.
pub fn render_with_ring(
    input: &Context<'_, PieDiagram, PieDiagramConfig>,
    animation: Option<crate::animation::Animation>,
    use_ring: bool,
) -> Result<String, RenderError> {
    let ring = use_ring && input.section.legend_position == "right";
    let mut drawing = animation.map(|options| crate::animation::Drawing::new(input.id, options));
    let tokens = input.theme.light;
    let config = input.section;
    let sections = &input.diagram.sections;
    let mut sector_times = if animation.is_some() {
        vec![None; sections.len()]
    } else {
        Vec::new()
    };
    let sans = input
        .text_fonts()
        .face(FontWeight::Normal, FontStyle::Normal)?;

    let weight = crate::svg::chart_emphasis(&sans);
    let outer_stroke_width = tokens.pie_outer_stroke_width.px().unwrap_or(2.0);
    let stroke_padding = tokens.pie_stroke_width.px().unwrap_or(2.0).abs() + 1.0;
    let inner_hole = if ring {
        0.67
    } else if config.donut_hole > 0.0 && config.donut_hole <= 0.9 {
        config.donut_hole
    } else {
        0.0
    };
    let radius = if ring {
        136.0
    } else {
        PIE_WIDTH.min(HEIGHT) / 2.0 - MARGIN
    };
    let center_x = if ring { radius + 24.0 } else { PIE_WIDTH / 2.0 };
    let legend_x = radius + 32.0;
    let label_radius = radius * config.text_position;
    let inner_radius = inner_hole * radius;

    let total: f64 = sections.iter().map(|section| section.value).sum();
    let arcs = pie_arcs(sections, total);
    let visible: Vec<&Slice<'_>> = arcs
        .iter()
        .filter(|arc| to_fixed0(arc.section.value / total * 100.0) != "0")
        .collect();

    let section_size = tokens.pie_section_text_size.px().unwrap_or(16.0);
    let legend_size = tokens.pie_legend_text_size.px().unwrap_or(16.0);
    let title_size = tokens.pie_title_text_size.px().unwrap_or(25.0);

    let fonts = input.text_fonts();
    let always_on = input.globals.markdown_always_on(None, false);
    let legend_labels: Vec<String> = sections
        .iter()
        .map(|section| {
            let label = pie_text(&section.label);
            if input.diagram.show_data {
                format!("{label} [{}]", number(section.value))
            } else {
                label
            }
        })
        .collect();
    // Mermaid 13 reads the title and the legend as it reads every label (D225, #1368): a legend
    // label written as a markdown string is Markdown without its backticks, and the `showData`
    // suffix is plain text after it.
    let legend_rich: Vec<Option<ChartLabel>> = sections
        .iter()
        .map(|section| {
            let marked = quoted_markdown(&format!("\"{}\"", section.label)).is_some();
            let written = if marked {
                &section.label[1..section.label.len() - 1]
            } else {
                section.label.as_str()
            };
            let text = if input.diagram.show_data {
                format!("{written} [{}]", number(section.value))
            } else {
                written.to_owned()
            };
            let label = ChartLabel::read(
                &fonts,
                &text,
                legend_size,
                marked || always_on,
                None,
                FontStyle::Normal,
            )?;
            Ok((!label.is_plain()).then_some(label))
        })
        .collect::<Result<_, RenderError>>()?;
    // The legend's widths are the boxes its `getBoundingClientRect` gives (`pieRenderer.ts` 183-188).
    let mut longest_text_width: f64 = 0.0;
    for (label, rich) in legend_labels.iter().zip(&legend_rich) {
        let width = match rich {
            Some(rich) => rich.width(),
            None => measure_box(&sans, label, legend_size)?.width(),
        };
        longest_text_width = longest_text_width.max(width);
    }

    let legend_height = if ring {
        (legend_size * 2.35).max(40.0)
    } else {
        LEGEND_RECT_SIZE + LEGEND_SPACING
    };
    let mut values = Vec::new();
    let mut value_width = 0.0_f64;
    let mut percent_width = 0.0_f64;
    let sum = if ring && total.is_finite() {
        number(total)
    } else {
        String::new()
    };
    if ring {
        for section in sections {
            let value = if input.diagram.show_data {
                String::new()
            } else {
                number(section.value)
            };
            let percent = if total > 0.0 && section.value > 0.0 && section.value / total < 0.01 {
                "<1%".to_owned()
            } else if total > 0.0 {
                slice_text(section, total)
            } else {
                "0%".to_owned()
            };
            value_width = value_width.max(measure_box(&sans, &value, legend_size)?.width());
            percent_width = percent_width.max(measure_box(&sans, &percent, legend_size)?.width());
            values.push((value, percent));
        }
    }
    let value_x = 24.0 + longest_text_width + 32.0 + value_width;
    let percent_x = value_x + 24.0 + percent_width;
    // A row is taller by the extra lines of its label, and the rows after it move down.
    let row_extras: Vec<f64> = legend_rich
        .iter()
        .map(|rich| rich.as_ref().map_or(0.0, ChartLabel::extra_height))
        .collect();
    let mut extra_above = 0.0;
    let row_tops: Vec<f64> = row_extras
        .iter()
        .enumerate()
        .map(|(index, extra)| {
            let top = index as f64 * legend_height + extra_above;
            extra_above += extra;
            top
        })
        .collect();
    let total_legend_height = sections.len() as f64 * legend_height + extra_above;
    let mut chart_height = HEIGHT;
    let mut chart_width = PIE_WIDTH + MARGIN;
    let legend_offset = total_legend_height / 2.0;
    let horizontal_text = -longest_text_width / 2.0 - (LEGEND_RECT_SIZE + LEGEND_SPACING);
    let mut pie_transform: Option<String> = None;
    let legend_transform = |index: usize| -> String {
        let (x, y) = match config.legend_position.as_str() {
            "center" => (horizontal_text, row_tops[index] - legend_offset),
            "top" => (horizontal_text, row_tops[index] - radius),
            "bottom" => (horizontal_text, row_tops[index] - (-radius - legend_height)),
            "left" => (
                -radius - (LEGEND_RECT_SIZE + LEGEND_SPACING),
                row_tops[index] - legend_offset,
            ),
            _ => (12.0 * LEGEND_RECT_SIZE, row_tops[index] - legend_offset),
        };
        format!("translate({}, {})", number(x), number(y))
    };
    match config.legend_position.as_str() {
        "center" => {}
        "top" => {
            chart_height += total_legend_height;
            pie_transform = Some(format!(
                "translate(0, {})",
                number(total_legend_height + legend_height)
            ));
        }
        "bottom" => chart_height += total_legend_height,
        "left" => {
            chart_width += LEGEND_RECT_SIZE + LEGEND_SPACING + longest_text_width;
            pie_transform = Some(format!(
                "translate({}, 0)",
                number(longest_text_width + LEGEND_RECT_SIZE + LEGEND_SPACING)
            ));
        }
        _ => chart_width += LEGEND_RECT_SIZE + LEGEND_SPACING + longest_text_width,
    }

    let title = pie_text(&input.diagram.title);
    let title = title.as_str();
    // The title is centered by `text-anchor: middle` on its advance, and the view box takes its box.
    let title_advance = if title.is_empty() {
        0.0
    } else {
        layout_width(measure(&sans, title, title_size)?)
    };
    let title_rich = ChartLabel::read(
        &fonts,
        &input.diagram.title,
        title_size,
        always_on,
        None,
        FontStyle::Normal,
    )?;
    let title_rich = (!title.is_empty() && !title_rich.is_plain()).then_some(title_rich);
    let title_extra = title_rich.as_ref().map_or(0.0, ChartLabel::extra_height);
    let title_width = if let Some(rich) = &title_rich {
        rich.width()
    } else if title.is_empty() {
        0.0
    } else {
        measure_box(&sans, title, title_size)?.width()
    };
    let title_left = PIE_WIDTH / 2.0 - title_width / 2.0;
    let title_right = PIE_WIDTH / 2.0 + title_width / 2.0;
    let view_box_x = 0.0_f64.min(title_left);
    let view_box_right = chart_width.max(title_right);
    let (view_box_x, total_width, center_y) = if ring {
        let heading = if title.is_empty() {
            0.0
        } else {
            title_size + 22.0 + title_extra
        };
        chart_height = (radius * 2.0 + 40.0).max(total_legend_height + 36.0) + heading;
        (
            0.0,
            (center_x + legend_x + percent_x + 24.0).max(title_width + 48.0),
            (chart_height + heading) / 2.0,
        )
    } else {
        // The lines of a title grow up from its baseline, and the view box with them.
        chart_height += title_extra;
        (
            view_box_x,
            layout_unit(view_box_right - view_box_x),
            HEIGHT / 2.0,
        )
    };
    let view_box_y = if title_extra > 0.0 && !ring {
        -title_extra
    } else {
        0.0
    };

    let slice_labels: Vec<String> = visible
        .iter()
        .map(|arc| slice_text(arc.section, total))
        .collect();

    // Every text the diagram draws, to subset the font once for the whole diagram.
    let mut runs: Vec<Run<'_, '_>> = Vec::new();
    runs.push(Run {
        text: title,
        face: &sans,
    });
    for (label, rich) in legend_labels.iter().zip(&legend_rich) {
        match rich {
            Some(rich) => runs.extend(rich.text_runs()),
            None => runs.push(Run {
                text: label,
                face: &sans,
            }),
        }
    }
    if let Some(rich) = &title_rich {
        runs.extend(rich.text_runs());
    }
    for label in &slice_labels {
        runs.push(Run {
            text: label,
            face: &sans,
        });
    }
    // The total and the values are drawn at weight 600: in the bold face once a label embeds it.
    let emphasis =
        emphasis_face(&mut legend_rich.iter().flatten().chain(&title_rich)).unwrap_or(&sans);
    if ring {
        runs.push(Run {
            text: &sum,
            face: emphasis,
        });
        for (v, p) in &values {
            runs.push(Run {
                text: v,
                face: emphasis,
            });
            runs.push(Run {
                text: p,
                face: &sans,
            });
        }
    }
    let families = embed_runs(&runs)?;
    let family_name = sans.css_reference().unwrap_or_else(|| {
        families.first().map_or_else(
            || "\"sans-serif\"".to_owned(),
            |family| family.css_family.clone(),
        )
    });

    let mut body = String::with_capacity(256 + sections.len() * 320);
    // `appendDivSvgG` leaves an empty group before the diagram's own elements (`mermaidAPI.ts:418`).
    body.push_str("<g></g><g transform=\"translate(");
    push_number(&mut body, center_x);
    body.push(',');
    push_number(&mut body, center_y);
    body.push_str(")\">");
    if let Some(transform) = pie_transform.as_deref() {
        body.push_str("<g transform=\"");
        body.push_str(transform);
        body.push_str("\">");
    } else {
        body.push_str("<g>");
    }
    body.push_str("<circle class=\"pieOuterCircle\" cx=\"0\" cy=\"0\" r=\"");
    push_number(&mut body, radius + outer_stroke_width / 2.0);
    body.push('"');
    push_attribute(&mut body, "stroke", &tokens.pie_outer_stroke_color);
    body.push_str("/>");
    let mut elem = String::new();
    for arc in &visible {
        let write_slice = |out: &mut String| {
            out.push_str("<path class=\"pieCircle ");
            out.push_str(slot_class(arc.index));
            if config.highlight_slice == "hover" {
                out.push_str(" highlightedOnHover");
            } else if config.highlight_slice == arc.section.label {
                out.push_str(" highlighted");
            }
            out.push_str("\" d=\"");
            out.push_str(&arc_path(inner_radius, radius, arc.start, arc.end));
            out.push('"');
            push_attribute(out, "fill", slot_color(tokens, arc.index));
            push_attribute(out, "stroke", &tokens.pie_stroke_color);
            out.push_str("/>");
        };
        if let Some(drawing) = &mut drawing {
            elem.clear();
            write_slice(&mut elem);
            let length = radius * (arc.end - arc.start);
            let timing = drawing.next(length)?;
            let half = radius / 2.0;
            let point = |angle: f64| (half * sin(angle), -half * cos(angle));
            let (x1, y1) = point(arc.start);
            let (xm, ym) = point((arc.start + arc.end) / 2.0);
            let (x2, y2) = point(arc.end);
            // Extend tangentially past both radial borders so the mask includes the whole
            // stroke. Clipping half of it makes separators thicken when the mask releases.
            let d = format!(
                "M{},{}L{},{}A{},{},0,0,1,{},{}A{},{},0,0,1,{},{}L{},{}",
                number(x1 - stroke_padding * cos(arc.start)),
                number(y1 - stroke_padding * sin(arc.start)),
                number(x1),
                number(y1),
                number(half),
                number(half),
                number(xm),
                number(ym),
                number(half),
                number(half),
                number(x2),
                number(y2),
                number(x2 + stroke_padding * cos(arc.end)),
                number(y2 + stroke_padding * sin(arc.end))
            );
            body.push_str(&drawing.masked(
                &elem,
                &d,
                timing,
                radius + stroke_padding.max(outer_stroke_width) * 4.0,
                length,
            ));
            sector_times[arc.index] = Some(timing);
        } else {
            write_slice(&mut body);
        }
    }
    if ring && !sum.is_empty() {
        let width = measure_box(&sans, &sum, 44.0)?.width().max(1.0);
        let size = 44.0 * (inner_radius * 1.65 / width).min(1.0);
        body.push_str(
            r#"<text class="pie-total" text-anchor="middle" dominant-baseline="central" font-size=""#,
        );
        push_number(&mut body, size);
        body.push_str("\" font-weight=\"");
        body.push_str(weight);
        body.push_str("\" fill=\"var(--pieTitleTextColor)\" font-family=\"");
        escape_into(&mut body, &family_name);
        body.push_str("\">");
        label_text_into(&mut body, &sum, &sans);
        body.push_str("</text>");
    }
    for (arc, text) in visible.iter().zip(&slice_labels).filter(|_| !ring) {
        let middle = (arc.start + arc.end) / 2.0 - PI / 2.0;
        let (sin, cos) = sin_cos(middle);
        let (cx, cy) = (label_radius * cos, label_radius * sin);
        let width = layout_width(measure(&sans, text, section_size)?);
        let write_label = |out: &mut String| {
            out.push_str("<text class=\"slice\"");
            push_attribute(out, "fill", &tokens.pie_section_text_color);
            out.push_str(" x=\"");
            push_number(out, cx - width / 2.0);
            out.push_str("\" y=\"");
            push_number(out, cy);
            out.push_str("\">");
            label_text_into(out, text, &sans);
            out.push_str("</text>");
        };
        if let Some(drawing) = &mut drawing {
            elem.clear();
            write_label(&mut elem);
            let timing = sector_times[arc.index].unwrap();
            body.push_str(&drawing.fade(
                &elem,
                crate::animation::Timing {
                    start: timing.start + timing.duration * 0.65,
                    duration: 80.0_f64.min(timing.duration * 0.35),
                },
                "label",
            ));
        } else {
            write_label(&mut body);
        }
    }
    body.push_str("</g>");

    let title_x = if ring {
        24.0 - center_x
    } else {
        -title_advance / 2.0
    };
    let title_y = if ring {
        title_size + 10.0 - center_y
    } else {
        -(HEIGHT - 50.0) / 2.0
    };
    if let Some(rich) = &title_rich {
        let mut attributes = String::from(" class=\"pieTitleText\"");
        push_attribute(&mut attributes, "fill", &tokens.pie_title_text_color);
        let (anchor, x, y) = if ring {
            (TextAnchor::Start, title_x, title_y)
        } else {
            (TextAnchor::Middle, 0.0, title_y - title_extra)
        };
        rich.write(&mut body, anchor, x, y, &attributes);
    } else {
        body.push_str("<text class=\"pieTitleText\"");
        push_attribute(&mut body, "fill", &tokens.pie_title_text_color);
        body.push_str(" x=\"");
        push_number(&mut body, title_x);
        body.push_str("\" y=\"");
        push_number(&mut body, title_y);
        body.push_str("\">");
        label_text_into(&mut body, title, &sans);
        body.push_str("</text>");
    }

    let legend_end = sector_times
        .iter()
        .flatten()
        .map(|timing| timing.end())
        .fold(0.0, f64::max);
    for (index, label) in legend_labels.iter().enumerate() {
        let write_legend = |out: &mut String| {
            if ring {
                let (value, percent) = &values[index];
                let pitch = legend_height + row_extras[index];
                let y = row_tops[index] + pitch / 2.0 - legend_offset;
                out.push_str("<g class=\"legend\" transform=\"translate(");
                push_number(out, legend_x);
                out.push(',');
                push_number(out, y);
                out.push_str(")\" dominant-baseline=\"central\">");
                if index != 0 {
                    out.push_str("<path d=\"M0,");
                    push_number(out, -pitch / 2.0);
                    out.push('h');
                    push_number(out, percent_x);
                    out.push_str("\" stroke=\"var(--pieLegendTextColor)\" opacity=\".14\"/>");
                }
                out.push_str("<rect class=\"");
                out.push_str(slot_class(index));
                out.push_str("\" y=\"-6\" width=\"12\" height=\"12\" rx=\"3\"");
                push_attribute(out, "fill", slot_color(tokens, index));
                out.push_str("/>");
                if let Some(rich) = &legend_rich[index] {
                    // The block is centered on the row, on its own baselines.
                    let first = rich.ascent() - rich.height() / 2.0;
                    rich.write(
                        out,
                        TextAnchor::Start,
                        24.0,
                        first,
                        r#" dominant-baseline="auto""#,
                    );
                } else {
                    out.push_str("<text x=\"24\">");
                    label_text_into(out, label, &sans);
                    out.push_str("</text>");
                }
                out.push_str("<text x=\"");
                push_number(out, value_x);
                out.push_str("\" text-anchor=\"end\" font-weight=\"");
                out.push_str(weight);
                out.push_str("\">");
                label_text_into(out, value, &sans);
                out.push_str("</text><text class=\"slice\" x=\"");
                push_number(out, percent_x);
                out.push_str("\" text-anchor=\"end\" opacity=\".8\">");
                label_text_into(out, percent, &sans);
                out.push_str("</text></g>");
            } else {
                out.push_str("<g class=\"legend\" transform=\"");
                out.push_str(&legend_transform(index));
                out.push_str("\"><rect class=\"");
                out.push_str(slot_class(index));
                out.push_str("\" width=\"");
                push_number(out, LEGEND_RECT_SIZE);
                out.push_str("\" height=\"");
                push_number(out, LEGEND_RECT_SIZE);
                out.push('"');
                push_attribute(out, "fill", slot_color(tokens, index));
                push_attribute(out, "stroke", slot_color(tokens, index));
                out.push_str("/>");
                if let Some(rich) = &legend_rich[index] {
                    let mut attributes = String::new();
                    push_attribute(&mut attributes, "fill", &tokens.pie_legend_text_color);
                    rich.write(
                        out,
                        TextAnchor::Start,
                        LEGEND_RECT_SIZE + LEGEND_SPACING,
                        LEGEND_RECT_SIZE - LEGEND_SPACING,
                        &attributes,
                    );
                } else {
                    out.push_str("<text");
                    push_attribute(out, "fill", &tokens.pie_legend_text_color);
                    out.push_str(" x=\"");
                    push_number(out, LEGEND_RECT_SIZE + LEGEND_SPACING);
                    out.push_str("\" y=\"");
                    push_number(out, LEGEND_RECT_SIZE - LEGEND_SPACING);
                    out.push_str("\">");
                    label_text_into(out, label, &sans);
                    out.push_str("</text>");
                }
                out.push_str("</g>");
            }
        };
        if let Some(drawing) = &mut drawing {
            elem.clear();
            write_legend(&mut elem);
            // Entries for omitted, sub-percent sectors remain available after the drawing.
            let timing = sector_times[index].unwrap_or(crate::animation::Timing {
                start: legend_end,
                duration: 80.0,
            });
            body.push_str(&drawing.legend(&elem, timing));
        } else {
            write_legend(&mut body);
        }
    }
    body.push_str("</g>");

    let style = style_element(input.id, input.theme, &family_name, &families);
    if let Some(drawing) = drawing {
        body.push_str(&drawing.finish());
    }
    let mut svg = String::with_capacity(
        220 + input.id.len()
            + input.diagram.acc_title.len()
            + input.diagram.acc_descr.len()
            + style.len()
            + body.len(),
    );
    svg.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\" id=\"");
    escape_into(&mut svg, input.id);
    svg.push_str("\" ");
    if input.section.use_max_width {
        svg.push_str("width=\"100%\" style=\"max-width: ");
        push_number(&mut svg, total_width);
        svg.push_str("px;\"");
    } else {
        svg.push_str("height=\"");
        push_number(&mut svg, chart_height);
        svg.push_str("\" width=\"");
        push_number(&mut svg, total_width);
        svg.push('"');
    }
    svg.push_str(" viewBox=\"");
    push_number(&mut svg, view_box_x);
    svg.push(' ');
    push_number(&mut svg, view_box_y);
    svg.push(' ');
    push_number(&mut svg, total_width);
    svg.push(' ');
    push_number(&mut svg, chart_height);
    svg.push('"');
    a11y::push_root_attributes_into(
        &mut svg,
        input.id,
        "pie",
        &input.diagram.acc_title,
        &input.diagram.acc_descr,
    );
    svg.push('>');
    a11y::push_children_into(
        &mut svg,
        input.id,
        &input.diagram.acc_title,
        &input.diagram.acc_descr,
    );
    svg.push_str(&style);
    svg.push_str(&body);
    svg.push_str("</svg>");
    Ok(svg)
}

/// The slices with their angles, as `d3-shape`'s pie makes them: the slices that are at least one
/// per cent of the total, in order, sharing the full circle between them.
fn pie_arcs(sections: &[PieSection], total: f64) -> Vec<Slice<'_>> {
    let included: Vec<(usize, &PieSection)> = sections
        .iter()
        .enumerate()
        .filter(|(_, section)| (section.value / total) * 100.0 >= 1.0)
        .collect();
    let sum: f64 = included.iter().map(|(_, section)| section.value).sum();
    let k = if sum != 0.0 && !sum.is_nan() {
        2.0 * PI / sum
    } else {
        0.0
    };
    let mut angle = 0.0;
    included
        .into_iter()
        .map(|(index, section)| {
            let start = angle;
            angle += if section.value > 0.0 {
                section.value * k
            } else {
                0.0
            };
            Slice {
                section,
                index,
                start,
                end: angle,
            }
        })
        .collect()
}

const SLOT_CLASSES: [&str; SLICE_COLORS] = [
    "pie-slot-0",
    "pie-slot-1",
    "pie-slot-2",
    "pie-slot-3",
    "pie-slot-4",
    "pie-slot-5",
    "pie-slot-6",
    "pie-slot-7",
    "pie-slot-8",
    "pie-slot-9",
    "pie-slot-10",
    "pie-slot-11",
];

const PIE_TOKEN_NAMES: [&str; SLICE_COLORS] = [
    "pie1", "pie2", "pie3", "pie4", "pie5", "pie6", "pie7", "pie8", "pie9", "pie10", "pie11",
    "pie12",
];

/// The class of a slice's color slot: the slot is the position among the sections, wrapping around
/// after twelve colors.
fn slot_class(index: usize) -> &'static str {
    SLOT_CLASSES[index % SLICE_COLORS]
}

/// The color of the slot of a slice: `pie1` to `pie12`, wrapping around after twelve colors.
fn slot_color(tokens: &ThemeTokens, index: usize) -> &Token {
    tokens.pie.get(index % SLICE_COLORS + 1)
}

/// Appends the presentation attribute of a color token, with a leading space, or nothing when the
/// theme does not set the token.
fn push_attribute(out: &mut String, name: &str, token: &Token) {
    if let Some(color) = token.text() {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        escape_into(out, &color);
        out.push('"');
    }
}

/// Room for the pie rules besides its font faces and `<style>` tags: about 3 KiB.
const STYLE_RULES_CAPACITY: usize = 4 * 1024;

/// Appends the CSS custom property declarations of the color tokens of a set of tokens.
fn write_declarations(out: &mut String, tokens: &ThemeTokens) {
    let base = [
        ("pieStrokeColor", &tokens.pie_stroke_color),
        ("pieOuterStrokeColor", &tokens.pie_outer_stroke_color),
        ("pieTitleTextColor", &tokens.pie_title_text_color),
        ("pieSectionTextColor", &tokens.pie_section_text_color),
        ("pieLegendTextColor", &tokens.pie_legend_text_color),
    ];
    for (name, token) in base {
        if let Some(color) = token.text() {
            out.push_str("--");
            out.push_str(name);
            out.push_str(": ");
            out.push_str(&color);
            out.push(';');
        }
    }
    for (i, name) in PIE_TOKEN_NAMES.iter().enumerate() {
        if let Some(color) = tokens.pie.get(i + 1).text() {
            out.push_str("--");
            out.push_str(name);
            out.push_str(": ");
            out.push_str(&color);
            out.push(';');
        }
    }
}

/// The `<style>` element: the color tokens of the themes, the diagram's rules as `pieStyles.ts`
/// writes them with the colors as `var(…)` references, and the embedded font faces. Every rule is
/// scoped to the diagram's id.
fn style_element(
    id: &str,
    theme: ThemeView<'_>,
    family: &str,
    families: &[EmbeddedFamily],
) -> String {
    let tokens = theme.light;
    let stroke_width = tokens.pie_stroke_width.text().unwrap_or_default();
    let opacity = tokens.pie_opacity.text().unwrap_or_default();
    let outer_stroke_width = tokens.pie_outer_stroke_width.text().unwrap_or_default();
    let title_size = tokens.pie_title_text_size.text().unwrap_or_default();
    let section_size = tokens.pie_section_text_size.text().unwrap_or_default();
    let legend_size = tokens.pie_legend_text_size.text().unwrap_or_default();
    let stroke_width = crate::svg::css_declaration_value(&stroke_width, "");
    let opacity = crate::svg::css_declaration_value(&opacity, "");
    let outer_stroke_width = crate::svg::css_declaration_value(&outer_stroke_width, "");
    let title_size = crate::svg::css_declaration_value(&title_size, "");
    let section_size = crate::svg::css_declaration_value(&section_size, "");
    let legend_size = crate::svg::css_declaration_value(&legend_size, "");
    let family = crate::svg::css_declaration_value(family, "sans-serif");

    let mut out = String::with_capacity(
        "<style></style>".len() + font_faces_capacity(id, families) + STYLE_RULES_CAPACITY,
    );
    out.push_str("<style>");
    font_faces_css_into(&mut out, id, families);
    let rules_start = out.len();
    match theme.dark {
        None => {
            let _ = write!(out, "#{id}{{");
            write_declarations(&mut out, tokens);
            out.push('}');
        }
        Some(dark) => {
            let mut light_block = format!("#{id}{{");
            write_declarations(&mut light_block, tokens);
            light_block.push('}');
            let mut dark_block = format!("#{id}{{");
            write_declarations(&mut dark_block, dark);
            dark_block.push('}');
            out.push_str(&crate::scheme::both(&light_block, &dark_block));
        }
    }
    let _ = write!(
        out,
        "#{id} .pieCircle{{stroke: var(--pieStrokeColor);stroke-width: {stroke_width};opacity: {opacity};}}\
#{id} .pieCircle.highlighted{{scale: 1.05;opacity: 1;}}\
#{id} .pieCircle.highlightedOnHover:hover{{transition-duration: 250ms;scale: 1.05;opacity: 1;}}\
#{id} .pieOuterCircle{{stroke: var(--pieOuterStrokeColor);stroke-width: {outer_stroke_width};fill: none;}}\
#{id} .pieTitleText{{text-anchor: start;font-size: {title_size};fill: var(--pieTitleTextColor);font-family: {family};}}\
#{id} .slice{{font-family: {family};fill: var(--pieSectionTextColor);font-size: {section_size};}}\
#{id} .legend text{{fill: var(--pieLegendTextColor);font-family: {family};font-size: {legend_size};}}\
#{id} text{{white-space: pre;}}"
    );
    for slot in 0..SLICE_COLORS {
        let pie = slot + 1;
        let _ = write!(
            out,
            "#{id} .pieCircle.pie-slot-{slot}{{fill: var(--pie{pie});}}#{id} .legend rect.pie-slot-{slot}{{fill: var(--pie{pie}); stroke: var(--pie{pie});}}"
        );
    }
    escape_css_tail_in_place(&mut out, rules_start);
    out.push_str("</style>");
    out
}

/// A length rounded to the browser's layout unit of 1/64 px. A width that is not on that grid makes
/// the browser scale the drawing by a fraction, and it then lays the text out at the scaled size,
/// which moves the text's width by a few hundredths of a pixel. The reference's widths are on the
/// grid, because the browser measured them.
fn layout_unit(length: f64) -> f64 {
    (length * 64.0).round() / 64.0
}

/// The percentage of a slice, as the reference's `toFixed(0)` writes it.
fn to_fixed0(percent: f64) -> String {
    if percent.is_nan() {
        return "NaN".to_owned();
    }
    number((percent + 0.5).floor())
}

/// The text of a title or a slice's name, as Mermaid 13 reads it (decisions D225 and D561 of its
/// log): the codes and references are decoded, and a name labels do not decode stays as written.
fn pie_text(raw: &str) -> String {
    ferrigura_syntax::label::decode_label_entities(&ferrigura_syntax::label::decode_codes(raw))
        .into_owned()
}

/// The text of a slice's label: its share of the total in whole per cent.
fn slice_text(section: &PieSection, total: f64) -> String {
    format!("{}%", to_fixed0(section.value / total * 100.0))
}
