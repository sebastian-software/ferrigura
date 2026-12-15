//! Subgraph frames: a port of the `rect` cluster in
//! `packages/mermaid/src/rendering-util/rendering-elements/clusters.js`, for the `neo` and
//! `classic` looks. See `docs/diagrams/flowchart.md#clusters`.
//!
//! The frame is the laid-out box of the subgraph, widened to its title when the title and the
//! padding do not fit. The title is a label laid out with the wrapping of `clusters.js`, placed on
//! the top edge. The colors of the frame are the presentation attributes of decision 0011; the
//! rules of `style.rs` give the same colors through custom properties.

use ferrigura_model::flowchart::LabelType;
use ferrigura_model::theme::ThemeTokens;
use ferrigura_model::value::NumberText;

use super::Config;
use super::data::{Edge, Node};
use super::geom::{BBox, Point};
use super::label::{self, Anchor, LabelLayout, LabelSpec};
use super::palette::{self as style, Palette};
use crate::RenderError;
use crate::svg::escape;

/// The wrap width of a Markdown title that the layout has not sized yet (`createText`'s default).
const MARKDOWN_TITLE_WIDTH: f64 = 200.0;

/// The font size of the labels when the theme gives none (the schema's default).
const DEFAULT_FONT_SIZE: f64 = 16.0;

pub(super) fn legend_size(config: &Config<'_>) -> f64 {
    let size = config.theme.font_size.px().unwrap_or(DEFAULT_FONT_SIZE);
    if size == 14.0
        && config.section.design.is_some()
        && config.section.roles != crate::design::Roles::Class
    {
        18.0
    } else {
        size
    }
}

fn legend_style(config: &Config<'_>) -> &'static str {
    if legend_size(config) != config.theme.font_size.px().unwrap_or(DEFAULT_FONT_SIZE) {
        "font-size:18px"
    } else {
        ""
    }
}

/// A painted subgraph.
#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    /// The `<g class="cluster">` element.
    pub svg: String,
    /// Its box in absolute coordinates.
    pub bbox: BBox,
    /// The box of its title's text in absolute coordinates. A title is text, so `getBBox` counts it
    /// even when the frame has no height.
    pub title_box: BBox,
    /// The title as it is painted, so that the coordinator can subset the fonts for its runs
    /// (`LabelLayout::text_runs`).
    pub label: Option<LabelLayout>,
}

/// Paints a laid-out subgraph, as `insertCluster` does with the shape of the node: the `rect` frame
/// of a flowchart subgraph, or one of the state diagram's cluster kinds (`clusters.js`).
///
/// The node's `id` of the element is its `dom_id` as given: the caller prefixes it with the diagram's
/// id first, as `render.ts` does for every node, so that the ids of the subgraphs are unique in the
/// page.
///
/// # Errors
///
/// Returns an error if the subgraph has no position or size after the layout, or if a default font
/// cannot be read.
pub fn paint(node: &Node, config: &Config<'_>) -> Result<Cluster, RenderError> {
    paint_among(node, config, &[])
}

/// [`paint`] with the laid-out edges of the diagram, which the title of a `rect` frame moves aside
/// from in the default rendering (`docs/decisions/0023-the-default-rendering.md`).
///
/// # Errors
///
/// Returns the errors of [`paint`].
pub fn paint_among(
    node: &Node,
    config: &Config<'_>,
    edges: &[Edge],
) -> Result<Cluster, RenderError> {
    match node.shape.as_str() {
        "roundedWithTitle" => rounded_with_title(node, config, edges),
        "noteGroup" => Ok(note_group(node)),
        "divider" => Ok(divider(node, config)),
        _ => rect(node, config, edges),
    }
}

/// Whether a subgraph's shape is one of the cluster kinds that have no entry in the shape registry
/// (`clusters.js` 806-815: the state diagram's). Their labels are still measured as the others' are.
#[must_use]
pub fn is_cluster_kind(shape: &str) -> bool {
    matches!(shape, "roundedWithTitle" | "noteGroup" | "divider")
}

/// The `rect` cluster: the frame of a flowchart subgraph, with its title.
fn rect(node: &Node, config: &Config<'_>, edges: &[Edge]) -> Result<Cluster, RenderError> {
    let styles = style::style_list(&node.label_style);
    let width = match node.label_type {
        LabelType::Markdown => node.width.unwrap_or(MARKDOWN_TITLE_WIDTH),
        _ => f64::INFINITY,
    };
    let layout = if config.section.design.is_some() {
        label::layout_keeping_words
    } else {
        label::layout
    };
    let title = layout(&LabelSpec {
        fonts: config.fonts.clone(),
        text: &node.label,
        label_type: node.label_type,
        width,
        is_node: true,
        add_background: false,
        // No rule centers a cluster title: its lines start at the label's origin.
        anchor: Anchor::Start,
        wrap_in_style: false,
        styles: &styles,
        font_size: legend_size(config),
        title: false,
    })?;
    let mut frame = frame(node, title.bbox, title_top_margin(config))?;
    let gap = if config.section.design.is_some() {
        if config.section.roles == crate::design::Roles::Flowchart
            && title_top_margin(config) == 0.0
        {
            legend(&mut frame, title.bbox, edges)
        } else {
            frame.title.y += crate::design::GROUP_TITLE_TOP;
            frame.title.x = design_title_x(&frame, title.bbox, edges);
            String::new()
        }
    } else {
        String::new()
    };

    let palette = style::palette_of(config);
    let slot = palette
        .as_ref()
        .and_then(|palette| style::palette_slot(node.color_index, palette));
    let (fill, mut stroke) = presentation_colors(node, config.theme, palette.as_ref(), slot);
    // The default rendering frames a group with the group's own border and rounds its corners.
    let mut radius = String::new();
    if config.section.design.is_some() {
        stroke = config.theme.cluster_border.text();
        radius = format!(
            " rx=\"{0}\" ry=\"{0}\"",
            NumberText(crate::design::GROUP_RADIUS)
        );
    }
    let color_id = slot.map_or_else(String::new, |slot| {
        format!(" data-color-id=\"color-{slot}\"")
    });
    let style = style::node_style(node);
    let style = if style.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", escape(&style))
    };
    let fill = fill.map_or_else(String::new, |fill| format!(" fill=\"{}\"", escape(&fill)));
    let stroke = stroke.map_or_else(String::new, |stroke| {
        format!(" stroke=\"{}\"", escape(&stroke))
    });
    let bbox = frame.bbox;
    let title_box = title.bbox.translate(frame.title.x, frame.title.y);
    let svg = format!(
        "<g class=\"cluster {classes}\" id=\"{id}\" data-look=\"{look}\"{color_id}>\
         <rect{style}{radius} x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\"{fill}{stroke}{gap}/>\
         <g class=\"cluster-label \" transform=\"translate({tx}, {ty})\">{title}</g>\
         </g>",
        classes = escape(&node.css_classes),
        id = escape(&node.dom_id),
        look = escape(&node.look),
        x = NumberText(bbox.x),
        y = NumberText(bbox.y),
        width = NumberText(bbox.width),
        height = NumberText(bbox.height),
        tx = NumberText(frame.title.x),
        ty = NumberText(frame.title.y),
        title = title.svg(legend_style(config)),
    );
    Ok(Cluster {
        svg,
        bbox,
        title_box,
        label: Some(title),
    })
}

/// The color slot of a container as its `[data-color-id]` attribute and its palette colors
/// (`stampColorSlot`, `colorThemeGate.ts`): the attribute is written only when the theme has a
/// palette and the container has a slot.
fn colour_slot(node: &Node, config: &Config<'_>) -> (Option<usize>, String) {
    let palette = style::palette_of(config);
    let slot = palette
        .as_ref()
        .and_then(|palette| style::palette_slot(node.color_index, palette));
    let color_id = slot.map_or_else(String::new, |slot| {
        format!(" data-color-id=\"color-{slot}\"")
    });
    (slot, color_id)
}

/// The composite state (`roundedWithTitle`, `clusters.js` 175-306, classic and neo looks): an outer
/// rect in its own group, the title's label, and an inner rect for the body, under the title. The
/// title is `createLabel`, the plain text with the `row` class, and it is placed at the subgraph's
/// left edge plus the title's offset. The default uses the same border legend as a subgraph.
fn rounded_with_title(
    node: &Node,
    config: &Config<'_>,
    edges: &[Edge],
) -> Result<Cluster, RenderError> {
    let (_, color_id) = colour_slot(node, config);
    let title = label::layout(&LabelSpec {
        fonts: config.fonts.clone(),
        text: &node.label,
        label_type: LabelType::Text,
        width: f64::INFINITY,
        is_node: true,
        add_background: false,
        // A cluster title has no `text-anchor` of its own: its lines start at the label's origin.
        anchor: Anchor::Start,
        wrap_in_style: false,
        styles: &[],
        font_size: legend_size(config),
        title: false,
    })?;
    let (Some(layout_width), Some(layout_height), Some(x), Some(y)) =
        (node.width, node.height, node.x, node.y)
    else {
        return Err(RenderError::Layout(format!(
            "the subgraph {} has no position or size after the layout",
            node.id
        )));
    };
    let padding = 0.0;
    let text_width = title.bbox.width;
    let width = if layout_width <= text_width + node.padding {
        text_width + node.padding
    } else {
        layout_width
    } + padding;
    let height = layout_height + padding;
    let inner_height = layout_height + padding - title.bbox.height - 6.0;
    let outer_x = x - width / 2.0;
    let outer_y = y - height / 2.0;
    let inner_y = y - layout_height / 2.0 + title.bbox.height + 2.0;
    let outer = BBox::new(outer_x, outer_y, width, height);
    let (label_x, label_y, gap) = if config.section.design.is_some() {
        let mut frame = Frame {
            bbox: outer,
            title: Point::new(0.0, outer_y + crate::design::GROUP_TITLE_TOP),
        };
        let gap = legend(&mut frame, title.bbox, edges);
        (frame.title.x, frame.title.y, gap)
    } else {
        (x - text_width / 2.0, outer_y + 1.0 - 3.0, String::new())
    };
    let svg = format!(
        "<g class=\"{classes}\" id=\"{id}\" data-id=\"{node_id}\" data-look=\"{look}\"{color_id}>\
         <g><rect class=\"outer\" x=\"{outer_x}\" y=\"{outer_y}\" width=\"{width}\" height=\"{height}\" data-look=\"{look}\"{gap}/></g>\
         <g class=\"cluster-label\" transform=\"translate({label_x}, {label_y})\">{title}</g>\
         <rect class=\"inner\" x=\"{outer_x}\" y=\"{inner_y}\" width=\"{width}\" height=\"{inner_height}\"/>\
         </g>",
        classes = escape(&node.css_classes),
        id = escape(&node.dom_id),
        node_id = escape(&node.id),
        look = escape(&node.look),
        outer_x = NumberText(outer_x),
        outer_y = NumberText(outer_y),
        width = NumberText(width),
        height = NumberText(height),
        inner_y = NumberText(inner_y),
        inner_height = NumberText(inner_height),
        label_x = NumberText(label_x),
        label_y = NumberText(label_y),
        title = title.svg(legend_style(config)),
    );
    Ok(Cluster {
        svg,
        bbox: outer,
        title_box: title.bbox.translate(label_x, label_y),
        label: Some(title),
    })
}

/// The note group of a composite's note (`noteGroup`, `clusters.js` 144-173): an unfilled rect
/// around the note, in a group of its own. It has no title.
fn note_group(node: &Node) -> Cluster {
    let width = node.width.unwrap_or(0.0);
    let height = node.height.unwrap_or(0.0);
    let x = node.x.unwrap_or(0.0) - width / 2.0;
    let y = node.y.unwrap_or(0.0) - height / 2.0;
    let bbox = BBox::new(x, y, width, height);
    let svg = format!(
        "<g class=\"note-cluster\" id=\"{id}\"><rect x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\" fill=\"none\"/></g>",
        id = escape(&node.dom_id),
        x = NumberText(x),
        y = NumberText(y),
        width = NumberText(width),
        height = NumberText(height),
    );
    Cluster {
        svg,
        bbox,
        title_box: BBox::default(),
        label: None,
    }
}

/// A concurrency region (`divider`, `clusters.js` 419-522): a rect with the `divider` class, in a
/// group of its own, and no title. Its color slot is its parent's, see `dataFetcher.ts`.
fn divider(node: &Node, config: &Config<'_>) -> Cluster {
    let (_, color_id) = colour_slot(node, config);
    let width = node.width.unwrap_or(0.0);
    let height = node.height.unwrap_or(0.0);
    let x = node.x.unwrap_or(0.0) - width / 2.0;
    let y = node.y.unwrap_or(0.0) - height / 2.0;
    let bbox = BBox::new(x, y, width, height);
    let svg = format!(
        "<g class=\"{classes}\" id=\"{id}\" data-look=\"{look}\"{color_id}><g><rect class=\"divider\" x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\" data-look=\"{look}\"/></g></g>",
        classes = escape(&node.css_classes),
        id = escape(&node.dom_id),
        look = escape(&node.look),
        x = NumberText(x),
        y = NumberText(y),
        width = NumberText(width),
        height = NumberText(height),
    );
    Cluster {
        svg,
        bbox,
        title_box: BBox::default(),
        label: None,
    }
}

/// The frame of a rect cluster and the place of its title.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    /// The rect, in absolute coordinates.
    bbox: BBox,
    /// The top-left corner of the title's group.
    title: Point,
}

/// The frame of a cluster: its laid-out center and height, and the width of its layout, widened to
/// the title plus the padding when that is wider (`clusters.js` 53-72). The title is centered on the
/// frame's center line, `title_top_margin` below the top edge.
fn frame(node: &Node, title: BBox, title_top_margin: f64) -> Result<Frame, RenderError> {
    let (Some(layout_width), Some(height), Some(x), Some(y)) =
        (node.width, node.height, node.x, node.y)
    else {
        return Err(RenderError::Layout(format!(
            "the subgraph {} has no position or size after the layout",
            node.id
        )));
    };
    let padding = node.padding;
    let width = if layout_width <= title.width + padding {
        title.width + padding
    } else {
        layout_width
    };
    Ok(Frame {
        bbox: BBox::new(x - width / 2.0, y - height / 2.0, width, height),
        title: Point::new(x - title.width / 2.0, y - height / 2.0 + title_top_margin),
    })
}

/// Open the rounded rectangle's stroke around the measured ink, leaving its fill intact.
/// SVG starts a rounded rect at the top left tangent. The final dash covers the rest of the
/// perimeter. No page-colored mask is needed, even inside another tinted group.
fn legend(frame: &mut Frame, title: BBox, edges: &[Edge]) -> String {
    let b = frame.bbox;
    let radius = crate::design::GROUP_RADIUS
        .min(b.width / 2.0)
        .min(b.height / 2.0);
    frame.title.y = b.y - title.height / 2.0;
    let inset = crate::design::GROUP_SIDE_PADDING;
    let x = free_title_x(frame, title, edges, inset).or_else(|| {
        // Preserve the arrowhead of a transition ending at the frame. A through edge,
        // however, can leave a gap behind the title just as it does for an edge label.
        let ends_here = edges.iter().any(|edge| {
            [edge.points.first(), edge.points.last()]
                .into_iter()
                .flatten()
                .any(|p| {
                    p.x >= b.x && p.x <= b.right() && (p.y - b.y).abs() <= title.height / 2.0 + 4.0
                })
        });
        (!ends_here && b.width >= title.width + 2.0 * inset).then_some(b.x + inset)
    });
    if let Some(x) = x.filter(|x| title.width > 0.0 && *x - b.x >= radius + 6.0 && b.height > 0.0) {
        frame.title = Point::new(x - title.x, frame.title.y - title.y);
        return format!(
            " stroke-dasharray=\"{} {} {} 0\"",
            NumberText(x - b.x - radius - 6.0),
            NumberText(title.width + 12.0),
            NumberText(2.0 * (b.width + b.height)),
        );
    }
    // A very narrow frame or an occupied border still has its reserved inner title row.
    frame.title.y = b.y + crate::design::GROUP_TITLE_TOP;
    frame.title.x = design_title_x(frame, title, edges);
    String::new()
}

/// Only interrupt edges if a segment crosses the title. A clear frame needs no SVG mask.
pub(super) fn title_gap(title: BBox, edges: &[Edge]) -> Option<BBox> {
    let area = BBox::new(
        title.x - 4.0,
        title.y - 4.0,
        title.width + 8.0,
        title.height + 8.0,
    );
    edges
        .iter()
        .any(|edge| {
            edge.points.windows(2).any(|p| {
                p[0].x.min(p[1].x) < area.right()
                    && p[0].x.max(p[1].x) > area.x
                    && p[0].y.min(p[1].y) < area.bottom()
                    && p[0].y.max(p[1].y) > area.y
            })
        })
        .then_some(area)
}

/// The distance of a title from the left edge of its frame in the default rendering.
const DESIGN_TITLE_INSET: f64 = 16.0;

/// The room a title keeps from an edge that crosses its row in the default rendering.
const DESIGN_TITLE_CLEARANCE: f64 = 8.0;

/// The left edge of a frame's title in the default rendering: at the left of the frame, and moved
/// right past every edge that crosses the title's row, so that no edge runs through the text. When
/// the row has no free place that is wide enough, the title stays at the left.
fn design_title_x(frame: &Frame, title: BBox, edges: &[Edge]) -> f64 {
    free_title_x(frame, title, edges, DESIGN_TITLE_INSET).unwrap_or_else(|| {
        frame.bbox.x
            + DESIGN_TITLE_INSET
                .min((frame.bbox.width - title.width) / 2.0)
                .max(0.0)
    })
}

fn free_title_x(frame: &Frame, title: BBox, edges: &[Edge], inset: f64) -> Option<f64> {
    let left = frame.bbox.x;
    let right = left + frame.bbox.width;
    let inset = inset.min((frame.bbox.width - title.width) / 2.0).max(0.0);
    let start = left + inset;
    let last = right - inset - title.width;
    let (top, bottom) = (frame.title.y, frame.title.y + title.height);

    // The spans of the row that an edge covers, each with its clearance.
    let mut covered: Vec<(f64, f64)> = Vec::new();
    for edge in edges {
        for pair in edge.points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (low, high) = (a.x.min(b.x), a.x.max(b.x));
            if a.y.min(b.y) < bottom && a.y.max(b.y) > top && low < right && high > left {
                covered.push((low - DESIGN_TITLE_CLEARANCE, high + DESIGN_TITLE_CLEARANCE));
            }
        }
    }
    covered.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut x = start;
    for (low, high) in covered {
        if x < high && x + title.width > low {
            x = high;
        }
    }
    (x <= last).then_some(x)
}

/// The top margin of a subgraph title (`getSubGraphTitleMargins`): zero unless the configuration sets it.
fn title_top_margin(config: &Config<'_>) -> f64 {
    config
        .section
        .flowchart
        .sub_graph_title_margin
        .as_ref()
        .and_then(|margin| margin.top)
        .unwrap_or(0) as f64
}

/// The fill and the stroke of a frame as presentation attributes (decision 0011). They are the
/// colors the rules give the frame: the palette slot's fill and border, else the cluster background
/// and border, where a neo frame takes the node border (`[data-look="neo"].cluster rect`). A neo
/// frame with a gradient stroke gets no stroke attribute, since the gradient has no color of its own
/// here.
fn presentation_colors(
    node: &Node,
    theme: &ThemeTokens,
    palette: Option<&Palette>,
    slot: Option<usize>,
) -> (Option<String>, Option<String>) {
    let fill = match (palette, slot) {
        (Some(palette), Some(slot)) if !palette.background.is_empty() => {
            Some(palette.background[slot % palette.background.len()].clone())
        }
        _ => theme.cluster_bkg.text(),
    };
    let stroke = match (palette, slot) {
        (Some(palette), Some(slot)) => Some(palette.border[slot].clone()),
        _ if node.look == "neo" => {
            if theme.use_gradient.truthy() {
                None
            } else {
                theme.node_border.text()
            }
        }
        _ => theme.cluster_border.text(),
    };
    (fill, stroke)
}

#[cfg(test)]
mod tests {
    use ferrigura_model::config::{MermaidConfig, defaults, typed};
    use ferrigura_model::theme::Theme;
    use ferrigura_model::value::Value;

    use super::super::Fixture;
    use super::*;

    /// A configuration with the given theme and look, from the defaults.
    fn config(theme: &str, look: &str) -> MermaidConfig {
        let mut value = defaults();
        if let Some(object) = value.as_object_mut() {
            object.insert("theme".to_owned(), Value::from(theme));
            object.insert("look".to_owned(), Value::from(look));
        }
        typed(&value).expect("the defaults read back into the configuration types")
    }

    /// A subgraph of the given layout: its center, its size and its padding.
    fn subgraph(width: f64, height: f64, x: f64, y: f64) -> Node {
        Node {
            id: "group".to_owned(),
            is_group: true,
            look: "neo".to_owned(),
            padding: 8.0,
            width: Some(width),
            height: Some(height),
            x: Some(x),
            y: Some(y),
            ..Node::default()
        }
    }

    /// The box of a title of the given size, as a label of that size measures it.
    fn title(width: f64, height: f64) -> BBox {
        LabelLayout::of_box(BBox::new(0.0, 0.0, width, height)).bbox
    }

    #[test]
    fn the_frame_keeps_its_layout_width_when_the_title_and_padding_fit() {
        let frame = frame(
            &subgraph(200.0, 140.0, 150.0, 100.0),
            title(100.0, 18.0),
            0.0,
        )
        .expect("a positioned subgraph");
        assert_eq!(frame.bbox, BBox::new(50.0, 30.0, 200.0, 140.0));
        assert_eq!(frame.title, Point::new(100.0, 30.0));
    }

    #[test]
    fn the_frame_grows_to_the_title_and_its_padding_when_the_layout_is_narrower() {
        let frame = frame(
            &subgraph(50.0, 140.0, 150.0, 100.0),
            title(100.0, 18.0),
            0.0,
        )
        .expect("a positioned subgraph");
        assert_eq!(frame.bbox, BBox::new(96.0, 30.0, 108.0, 140.0));
        assert_eq!(frame.title, Point::new(100.0, 30.0));
    }

    #[test]
    fn the_title_moves_down_by_the_top_margin_and_the_frame_does_not() {
        let frame = frame(
            &subgraph(200.0, 140.0, 150.0, 100.0),
            title(100.0, 18.0),
            5.0,
        )
        .expect("a positioned subgraph");
        assert_eq!(frame.bbox.y, 30.0);
        assert_eq!(frame.title.y, 35.0);
    }

    #[test]
    fn a_subgraph_without_a_position_is_an_error() {
        let node = Node {
            x: None,
            ..subgraph(200.0, 140.0, 0.0, 0.0)
        };
        assert!(frame(&node, title(10.0, 10.0), 0.0).is_err());
    }

    #[test]
    fn a_palette_slot_gives_the_frame_its_fill_and_border() {
        let theme = Theme::ReduxColor.variables(None);
        let fixture = Fixture::new(config("redux-color", "neo"), &theme);
        let config = fixture.config();
        let palette = style::palette(config.globals, config.theme);
        let node = Node {
            color_index: Some(1),
            ..subgraph(200.0, 140.0, 0.0, 0.0)
        };
        let slot = palette
            .as_ref()
            .and_then(|palette| style::palette_slot(node.color_index, palette));
        assert_eq!(
            presentation_colors(
                &node,
                &ThemeTokens::from_value(&theme),
                palette.as_ref(),
                slot
            ),
            (Some("#F0FDFA".to_owned()), Some("#2DD4BF".to_owned()))
        );
    }

    #[test]
    fn a_dark_palette_frame_is_filled_with_the_cluster_background() {
        let theme = Theme::ReduxDarkColor.variables(None);
        let fixture = Fixture::new(config("redux-dark-color", "neo"), &theme);
        let config = fixture.config();
        let palette = style::palette(config.globals, config.theme);
        let node = Node {
            color_index: Some(0),
            ..subgraph(200.0, 140.0, 0.0, 0.0)
        };
        let slot = palette
            .as_ref()
            .and_then(|palette| style::palette_slot(node.color_index, palette));
        assert_eq!(
            presentation_colors(
                &node,
                &ThemeTokens::from_value(&theme),
                palette.as_ref(),
                slot
            ),
            (Some("#1E1A2E".to_owned()), Some("#E879F9".to_owned()))
        );
    }

    #[test]
    fn a_neo_frame_without_a_slot_takes_the_node_border() {
        let theme = Theme::ReduxColor.variables(None);
        let node = subgraph(200.0, 140.0, 0.0, 0.0);
        assert_eq!(
            presentation_colors(&node, &ThemeTokens::from_value(&theme), None, None),
            (Some("#F9F9FB".to_owned()), Some("#28253D".to_owned()))
        );
    }

    #[test]
    fn a_classic_frame_takes_the_cluster_border() {
        let theme = Theme::ReduxColor.variables(None);
        let node = Node {
            look: "classic".to_owned(),
            ..subgraph(200.0, 140.0, 0.0, 0.0)
        };
        assert_eq!(
            presentation_colors(&node, &ThemeTokens::from_value(&theme), None, None),
            (Some("#F9F9FB".to_owned()), Some("#BDBCCC".to_owned()))
        );
    }

    #[test]
    fn a_gradient_neo_frame_gets_no_stroke_attribute() {
        let mut overrides = Value::empty_object();
        if let Some(object) = overrides.as_object_mut() {
            object.insert("useGradient".to_owned(), Value::Bool(true));
        }
        let theme = Theme::ReduxColor.variables(Some(&overrides));
        let node = subgraph(200.0, 140.0, 0.0, 0.0);
        assert_eq!(
            presentation_colors(&node, &ThemeTokens::from_value(&theme), None, None),
            (Some("#F9F9FB".to_owned()), None)
        );
    }

    /// A frame 200 wide at the origin with a title 50 wide and 20 tall in its top row.
    fn design_frame() -> (Frame, BBox) {
        let frame = Frame {
            bbox: BBox::new(0.0, 0.0, 200.0, 100.0),
            title: Point::new(75.0, 0.0),
        };
        (frame, BBox::new(0.0, 0.0, 50.0, 20.0))
    }

    /// An edge through the given points.
    fn edge_through(points: &[(f64, f64)]) -> Edge {
        Edge {
            points: points.iter().map(|&(x, y)| Point::new(x, y)).collect(),
            ..Edge::default()
        }
    }

    #[test]
    fn a_design_title_sits_at_the_left_of_its_frame() {
        let (frame, title) = design_frame();
        assert_eq!(design_title_x(&frame, title, &[]), 16.0);
        // An edge that crosses the row elsewhere, or passes below it, leaves the title there.
        let clear = [
            edge_through(&[(100.0, -40.0), (100.0, 50.0)]),
            edge_through(&[(30.0, 40.0), (30.0, 90.0)]),
        ];
        assert_eq!(design_title_x(&frame, title, &clear), 16.0);
    }

    #[test]
    fn a_design_title_moves_past_the_edges_that_cross_its_row() {
        let (frame, title) = design_frame();
        let one = [edge_through(&[(40.0, -40.0), (40.0, 50.0)])];
        assert_eq!(design_title_x(&frame, title, &one), 48.0);
        let two = [
            edge_through(&[(90.0, -40.0), (90.0, 50.0)]),
            edge_through(&[(40.0, -40.0), (40.0, 50.0)]),
        ];
        assert_eq!(design_title_x(&frame, title, &two), 98.0);
    }

    #[test]
    fn a_design_title_without_a_free_place_stays_at_the_left() {
        let (frame, title) = design_frame();
        let crowded = [
            edge_through(&[(40.0, -40.0), (40.0, 50.0)]),
            edge_through(&[(100.0, -40.0), (100.0, 50.0)]),
            edge_through(&[(160.0, -40.0), (160.0, 50.0)]),
        ];
        assert_eq!(design_title_x(&frame, title, &crowded), 16.0);
        // A title as wide as its frame has no inset.
        let wide = BBox::new(0.0, 0.0, 200.0, 20.0);
        assert_eq!(design_title_x(&frame, wide, &[]), 0.0);
    }
}
