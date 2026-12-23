//! Subgraph frames: a port of the `rect` cluster in
//! `packages/mermaid/src/rendering-util/rendering-elements/clusters.js`, for the `neo` and
//! `classic` looks. See `docs/diagrams/flowchart.md#clusters`.
//!
//! The frame is the laid-out box of the subgraph, widened to its title when the title and the
//! padding do not fit. The title is a label laid out with the wrapping of `clusters.js`, placed on
//! the top edge. The colors of the frame are the presentation attributes of decision 0011; the
//! rules of `style.rs` give the same colors through custom properties.

use ferrigura_model::flowchart::LabelType;
use ferrigura_model::value::NumberText;

use super::Config;
use super::data::{Edge, Node};
use super::geom::{BBox, Point};
use super::label::{self, Anchor, LabelLayout, LabelSpec};
use super::palette as style;
use crate::RenderError;
use crate::svg::escape;

/// The wrap width of a Markdown title that the layout has not sized yet (`createText`'s default).
const MARKDOWN_TITLE_WIDTH: f64 = 200.0;

/// The font size of the labels when the theme gives none (the schema's default).
const DEFAULT_FONT_SIZE: f64 = 16.0;

pub(super) fn legend_size(config: &Config<'_>) -> f64 {
    let size = config.theme.font_size.px().unwrap_or(DEFAULT_FONT_SIZE);
    if size == 14.0 && config.section.roles != crate::style::Roles::Class {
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

/// Where a group's title sits in its frame (`groupTitlePosition`, `id@{ titlePosition: … }`;
/// Mermaid 13, D624 and D899): along the top or the bottom border, from the left, the middle or
/// the right, or `auto`. In the default rendering a title always slides along its border past the
/// edges that cross it; the position names the border and the place it starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitlePosition {
    /// `top-left`: the default rendering's own place.
    TopLeft,
    /// `top-center`.
    TopCenter,
    /// `top-right`.
    TopRight,
    /// `bottom-left`.
    BottomLeft,
    /// `bottom-center`.
    BottomCenter,
    /// `bottom-right`.
    BottomRight,
    /// `auto`: the first place along the top border that no edge crosses, else along the bottom
    /// border from its middle, else the top-left place.
    Auto,
}

impl TitlePosition {
    /// The position a value names, or `None` for any other value.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "top-left" => Self::TopLeft,
            "top-center" => Self::TopCenter,
            "top-right" => Self::TopRight,
            "bottom-left" => Self::BottomLeft,
            "bottom-center" => Self::BottomCenter,
            "bottom-right" => Self::BottomRight,
            "auto" => Self::Auto,
            _ => return None,
        })
    }

    /// Whether the title sits on the bottom border.
    #[must_use]
    pub const fn is_bottom(self) -> bool {
        matches!(
            self,
            Self::BottomLeft | Self::BottomCenter | Self::BottomRight
        )
    }

    /// The border and the place along it, for a position other than `auto`.
    const fn place(self) -> (Border, Align) {
        match self {
            Self::TopLeft | Self::Auto => (Border::Top, Align::Left),
            Self::TopCenter => (Border::Top, Align::Center),
            Self::TopRight => (Border::Top, Align::Right),
            Self::BottomLeft => (Border::Bottom, Align::Left),
            Self::BottomCenter => (Border::Bottom, Align::Center),
            Self::BottomRight => (Border::Bottom, Align::Right),
        }
    }
}

/// The border of a frame that holds its title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Border {
    Top,
    Bottom,
}

/// The place along its border that a title starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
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
        "divider" => Ok(divider(node)),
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
    let title = label::layout_keeping_words(&LabelSpec {
        fonts: config.fonts.clone(),
        text: &node.label,
        label_type: node.label_reading(),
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
    let position = node.title_position;
    let bottom = position.is_some_and(TitlePosition::is_bottom);
    let gap = if config.section.roles == crate::style::Roles::Flowchart
        && (title_top_margin(config) == 0.0 || bottom)
    {
        legend(&mut frame, title.bbox, edges, position)
    } else {
        // A class namespace keeps its title in a row of its own inside the frame.
        let (border, align) = position.map_or((Border::Top, Align::Left), TitlePosition::place);
        inner_row(&mut frame, title.bbox, edges, border, align);
        String::new()
    };

    let fill = config.theme.cluster_bkg.text();
    let stroke = config.theme.cluster_border.text();
    let radius = format!(
        " rx=\"{0}\" ry=\"{0}\"",
        NumberText(crate::style::GROUP_RADIUS)
    );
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
        "<g class=\"cluster {classes}\" id=\"{id}\" data-look=\"{look}\">\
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

/// The composite state (`roundedWithTitle`, `clusters.js` 175-306): an outer rect in its own
/// group, the title's label in a border legend, and an inner rect for the body, under the title.
fn rounded_with_title(
    node: &Node,
    config: &Config<'_>,
    edges: &[Edge],
) -> Result<Cluster, RenderError> {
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
    let mut frame = Frame {
        bbox: outer,
        title: Point::new(0.0, outer_y + crate::style::GROUP_TITLE_TOP),
    };
    let gap = legend(&mut frame, title.bbox, edges, node.title_position);
    let (label_x, label_y) = (frame.title.x, frame.title.y);
    let svg = format!(
        "<g class=\"{classes}\" id=\"{id}\" data-id=\"{node_id}\" data-look=\"{look}\">\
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
/// group of its own, and no title.
fn divider(node: &Node) -> Cluster {
    let width = node.width.unwrap_or(0.0);
    let height = node.height.unwrap_or(0.0);
    let x = node.x.unwrap_or(0.0) - width / 2.0;
    let y = node.y.unwrap_or(0.0) - height / 2.0;
    let bbox = BBox::new(x, y, width, height);
    let svg = format!(
        "<g class=\"{classes}\" id=\"{id}\" data-look=\"{look}\"><g><rect class=\"divider\" x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\" data-look=\"{look}\"/></g></g>",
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
///
/// Without a position, and at `top-left`, the title starts at the left of the top border; the other
/// positions name the border and the place along it ([`TitlePosition`]). `auto` takes the first free
/// place along the top border, then along the bottom border from its middle.
fn legend(
    frame: &mut Frame,
    title: BBox,
    edges: &[Edge],
    position: Option<TitlePosition>,
) -> String {
    let (border, align) = match position {
        Some(TitlePosition::Auto) => {
            let top = border_frame(frame, title, Border::Top);
            if free_title_x(&top, title, edges, crate::style::GROUP_SIDE_PADDING).is_some() {
                (Border::Top, Align::Left)
            } else {
                let bottom = border_frame(frame, title, Border::Bottom);
                let preferred = start_x(&bottom, title, Align::Center, LEGEND_INSET);
                if free_title_x_near(&bottom, title, edges, preferred, LEGEND_INSET).is_some() {
                    (Border::Bottom, Align::Center)
                } else {
                    (Border::Top, Align::Left)
                }
            }
        }
        Some(position) => position.place(),
        None => (Border::Top, Align::Left),
    };
    let b = frame.bbox;
    let radius = crate::style::GROUP_RADIUS
        .min(b.width / 2.0)
        .min(b.height / 2.0);
    *frame = border_frame(frame, title, border);
    let inset = crate::style::GROUP_SIDE_PADDING;
    let edge_y = match border {
        Border::Top => b.y,
        Border::Bottom => b.bottom(),
    };
    let x = match align {
        Align::Left => free_title_x(frame, title, edges, inset),
        _ => {
            let preferred = start_x(frame, title, align, inset);
            free_title_x_near(frame, title, edges, preferred, inset)
        }
    }
    .or_else(|| {
        // Preserve the arrowhead of a transition ending at the frame. A through edge,
        // however, can leave a gap behind the title just as it does for an edge label.
        let ends_here = edges.iter().any(|edge| {
            [edge.points.first(), edge.points.last()]
                .into_iter()
                .flatten()
                .any(|p| {
                    p.x >= b.x
                        && p.x <= b.right()
                        && (p.y - edge_y).abs() <= title.height / 2.0 + 4.0
                })
        });
        (!ends_here && b.width >= title.width + 2.0 * inset).then_some(match align {
            Align::Left => b.x + inset,
            Align::Center => b.x + (b.width - title.width) / 2.0,
            Align::Right => b.right() - inset - title.width,
        })
    });
    let clear_of_corners = |x: f64| {
        x - b.x >= radius + 6.0
            && (align == Align::Left || b.right() - (x + title.width) >= radius + 6.0)
    };
    if let Some(x) = x.filter(|x| title.width > 0.0 && clear_of_corners(*x) && b.height > 0.0) {
        frame.title = Point::new(x - title.x, frame.title.y - title.y);
        // The stroke runs clockwise from the top left tangent: along the top, down the right
        // side and back along the bottom, so a gap in the bottom border starts at the title's
        // right end.
        let arc = std::f64::consts::FRAC_PI_2 * radius;
        let start = match border {
            Border::Top => x - b.x - radius - 6.0,
            Border::Bottom => {
                (b.width - 2.0 * radius)
                    + (b.height - 2.0 * radius)
                    + 2.0 * arc
                    + (b.right() - radius - (x + title.width + 6.0))
            }
        };
        return format!(
            " stroke-dasharray=\"{} {} {} 0\"",
            NumberText(start),
            NumberText(title.width + 12.0),
            NumberText(2.0 * (b.width + b.height)),
        );
    }
    // A very narrow frame or an occupied border still has its reserved inner title row.
    inner_row(frame, title, edges, border, align);
    String::new()
}

/// The frame with its title's top on the line of a border, so that the border runs through the
/// middle of the title.
fn border_frame(frame: &Frame, title: BBox, border: Border) -> Frame {
    let b = frame.bbox;
    let y = match border {
        Border::Top => b.y,
        Border::Bottom => b.bottom(),
    };
    Frame {
        bbox: b,
        title: Point::new(frame.title.x, y - title.height / 2.0),
    }
}

/// Puts a title in the row inside its frame along a border, [`crate::style::GROUP_TITLE_TOP`] from
/// it, moved past the edges that cross the row.
fn inner_row(frame: &mut Frame, title: BBox, edges: &[Edge], border: Border, align: Align) {
    frame.title.y = match border {
        Border::Top => frame.title.y.max(frame.bbox.y) + crate::style::GROUP_TITLE_TOP,
        Border::Bottom => frame.bbox.bottom() - crate::style::GROUP_TITLE_TOP - title.height,
    };
    frame.title.x = match align {
        Align::Left => title_x(frame, title, edges),
        _ => {
            let preferred = start_x(frame, title, align, TITLE_INSET);
            free_title_x_near(frame, title, edges, preferred, TITLE_INSET).unwrap_or(preferred)
        }
    };
}

/// The left edge of a title that starts from `align`: `inset` from the left or the right
/// side, or in the middle, and within the frame.
fn start_x(frame: &Frame, title: BBox, align: Align, inset: f64) -> f64 {
    let b = frame.bbox;
    let inset = inset.min((b.width - title.width) / 2.0).max(0.0);
    match align {
        Align::Left => b.x + inset,
        Align::Center => b.x + (b.width - title.width) / 2.0,
        Align::Right => b.right() - inset - title.width,
    }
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

/// The distance of a title in a border from the side of its frame.
const LEGEND_INSET: f64 = crate::style::GROUP_SIDE_PADDING;

/// The distance of a title from the left edge of its frame in the default rendering.
const TITLE_INSET: f64 = 16.0;

/// The room a title keeps from an edge that crosses its row in the default rendering.
const TITLE_CLEARANCE: f64 = 8.0;

/// The left edge of a frame's title in the default rendering: at the left of the frame, and moved
/// right past every edge that crosses the title's row, so that no edge runs through the text. When
/// the row has no free place that is wide enough, the title stays at the left.
fn title_x(frame: &Frame, title: BBox, edges: &[Edge]) -> f64 {
    free_title_x(frame, title, edges, TITLE_INSET).unwrap_or_else(|| {
        frame.bbox.x
            + TITLE_INSET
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
                covered.push((low - TITLE_CLEARANCE, high + TITLE_CLEARANCE));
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

/// The left edge of a title nearest `preferred` in its row where no edge crosses it, each edge with
/// its clearance, and `inset` from the sides of the frame; `None` when the row has no such
/// place.
fn free_title_x_near(
    frame: &Frame,
    title: BBox,
    edges: &[Edge],
    preferred: f64,
    inset: f64,
) -> Option<f64> {
    let left = frame.bbox.x;
    let right = left + frame.bbox.width;
    let inset = inset.min((frame.bbox.width - title.width) / 2.0).max(0.0);
    let (start, last) = (left + inset, right - inset - title.width);
    let (top, bottom) = (frame.title.y, frame.title.y + title.height);
    let covered: Vec<(f64, f64)> = edges
        .iter()
        .flat_map(|edge| edge.points.windows(2))
        .filter(|pair| {
            let (a, b) = (pair[0], pair[1]);
            a.y.min(b.y) < bottom
                && a.y.max(b.y) > top
                && a.x.min(b.x) < right
                && a.x.max(b.x) > left
        })
        .map(|pair| {
            let (low, high) = (pair[0].x.min(pair[1].x), pair[0].x.max(pair[1].x));
            (low - TITLE_CLEARANCE, high + TITLE_CLEARANCE)
        })
        .collect();
    let free = |x: f64| {
        x >= start - 1e-9
            && x <= last + 1e-9
            && covered
                .iter()
                .all(|&(low, high)| x >= high || x + title.width <= low)
    };
    std::iter::once(preferred.clamp(start, last.max(start)))
        .chain(
            covered
                .iter()
                .flat_map(|&(low, high)| [high, low - title.width]),
        )
        .filter(|&x| free(x))
        .min_by(|a, b| {
            (a - preferred)
                .abs()
                .total_cmp(&(b - preferred).abs())
                .then(a.total_cmp(b))
        })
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

#[cfg(test)]
mod tests {
    use super::*;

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

    /// A frame 200 wide at the origin with a title 50 wide and 20 tall in its top row.
    fn sample_frame() -> (Frame, BBox) {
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
    fn a_frame_title_sits_at_the_left_of_its_frame() {
        let (frame, title) = sample_frame();
        assert_eq!(title_x(&frame, title, &[]), 16.0);
        // An edge that crosses the row elsewhere, or passes below it, leaves the title there.
        let clear = [
            edge_through(&[(100.0, -40.0), (100.0, 50.0)]),
            edge_through(&[(30.0, 40.0), (30.0, 90.0)]),
        ];
        assert_eq!(title_x(&frame, title, &clear), 16.0);
    }

    #[test]
    fn a_frame_title_moves_past_the_edges_that_cross_its_row() {
        let (frame, title) = sample_frame();
        let one = [edge_through(&[(40.0, -40.0), (40.0, 50.0)])];
        assert_eq!(title_x(&frame, title, &one), 48.0);
        let two = [
            edge_through(&[(90.0, -40.0), (90.0, 50.0)]),
            edge_through(&[(40.0, -40.0), (40.0, 50.0)]),
        ];
        assert_eq!(title_x(&frame, title, &two), 98.0);
    }

    #[test]
    fn a_frame_title_without_a_free_place_stays_at_the_left() {
        let (frame, title) = sample_frame();
        let crowded = [
            edge_through(&[(40.0, -40.0), (40.0, 50.0)]),
            edge_through(&[(100.0, -40.0), (100.0, 50.0)]),
            edge_through(&[(160.0, -40.0), (160.0, 50.0)]),
        ];
        assert_eq!(title_x(&frame, title, &crowded), 16.0);
        // A title as wide as its frame has no inset.
        let wide = BBox::new(0.0, 0.0, 200.0, 20.0);
        assert_eq!(title_x(&frame, wide, &[]), 0.0);
    }

    #[test]
    fn a_title_position_names_its_border_and_its_place() {
        assert_eq!(
            TitlePosition::parse("bottom-center"),
            Some(TitlePosition::BottomCenter)
        );
        assert_eq!(TitlePosition::parse("auto"), Some(TitlePosition::Auto));
        for value in ["", "center", "Top-Left", "top-middle"] {
            assert_eq!(TitlePosition::parse(value), None, "{value}");
        }
        assert!(TitlePosition::BottomLeft.is_bottom());
        assert!(!TitlePosition::Auto.is_bottom());
        assert_eq!(TitlePosition::TopRight.place(), (Border::Top, Align::Right));
        assert_eq!(TitlePosition::Auto.place(), (Border::Top, Align::Left));
    }

    #[test]
    fn a_title_starts_from_the_side_or_the_middle_it_names() {
        let (frame, title) = sample_frame();
        assert_eq!(start_x(&frame, title, Align::Left, 16.0), 16.0);
        assert_eq!(start_x(&frame, title, Align::Center, 16.0), 75.0);
        assert_eq!(start_x(&frame, title, Align::Right, 16.0), 134.0);
    }

    #[test]
    fn a_centered_title_moves_to_the_nearest_free_place() {
        let (frame, title) = sample_frame();
        assert_eq!(
            free_title_x_near(&frame, title, &[], 75.0, 16.0),
            Some(75.0)
        );
        // An edge through the middle pushes the title to the nearer side of it.
        let middle = [edge_through(&[(110.0, -40.0), (110.0, 50.0)])];
        assert_eq!(
            free_title_x_near(&frame, title, &middle, 75.0, 16.0),
            Some(52.0)
        );
        let crowded = [
            edge_through(&[(40.0, -40.0), (40.0, 50.0)]),
            edge_through(&[(100.0, -40.0), (100.0, 50.0)]),
            edge_through(&[(160.0, -40.0), (160.0, 50.0)]),
        ];
        assert_eq!(free_title_x_near(&frame, title, &crowded, 75.0, 16.0), None);
    }

    #[test]
    fn a_bottom_row_sits_above_the_bottom_border() {
        let (mut frame, title) = sample_frame();
        inner_row(&mut frame, title, &[], Border::Bottom, Align::Right);
        assert_eq!(frame.title, Point::new(134.0, 100.0 - 12.0 - 20.0));
    }
}
