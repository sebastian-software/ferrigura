//! Node shapes: a port of `packages/mermaid/src/rendering-util/rendering-elements/nodes.ts`, the
//! shape handlers in `shapes/` and the intersect functions in `intersect/`, for the `neo` and
//! `classic` looks.
//!
//! A shape gets the node and its label laid out at its natural width, and returns its own SVG
//! elements in the node's coordinates (origin at the node's center), where the label goes, the box
//! of the whole node group, and how edges meet its outline. The box is what the reference's
//! `getBBox` gives for the node's `<g>`, shape and label together, and it is the size the layout
//! uses. See `docs/diagrams/flowchart.md#shapes`.
//!
//! Shapes that the reference draws with rough.js at roughness 0 are written as deterministic paths
//! with the same geometry (`rough`). The `handDrawn` look is out of scope; it takes the `classic`
//! geometry with plain elements.

mod arcs;
mod bpmn;
mod braces;
mod circle;
mod class_box;
mod collapsed_group;
mod composite;
mod containers;
mod cylinder;
mod decorated;
mod embedded;
mod er_box;
mod icon;
mod intersect;
mod person;
mod polygon;
mod rect;
mod rect_with_title;
mod rects;
mod registry;
mod rough;
mod stadium;
mod state;
mod symbols;
#[cfg(test)]
mod test_support;
mod util;
mod wave;

use ferrigura_syntax::sanitize::sanitize_text;
use ferrigura_syntax::url::guard_url;

use super::Config;
use super::clusters;
use super::data::Node;
use super::geom::{BBox, CenterBox, Point};
use super::label::{self, Anchor, LabelLayout, LabelSpec};
use crate::RenderError;
use crate::common::decode_entities;
use crate::style::{Role, Roles};
use crate::svg::{escape, escape_into, escape_url_attr_into, push_number};
use registry::Kind;

/// Relative to a 16 px row, a card has an 18 px name and 14 px supporting text.
const CARD_NAME_SCALE: f64 = 18.0 / 16.0;
const CARD_DETAIL_SCALE: f64 = 14.0 / 16.0;

/// Space above and below a process label, per side.
const PROCESS_INSET_Y: f64 = 12.0;

/// Keep box-shaped flowchart nodes as tall as a process with the same label.
fn box_padding_y(node: &Node, fallback: f64) -> f64 {
    if node.flowchart_style == super::data::FlowchartStyle::Other {
        2.0 * PROCESS_INSET_Y
    } else {
        fallback
    }
}

/// Whether the shape uses its resolved layout direction.
pub(super) fn uses_direction(node: &Node) -> bool {
    is_fork_or_join(node)
}

/// Whether the shape is the bar of a fork or a join.
pub(crate) fn is_fork_or_join(node: &Node) -> bool {
    registry::resolve_node(node) == Some(Kind::ForkJoin)
}

/// Whether the shape is the state diagram's choice, a pseudostate whose size is its own.
pub(crate) fn is_choice(node: &Node) -> bool {
    registry::resolve_node(node) == Some(Kind::Choice)
}

/// Whether the shape is a trapezoid or a parallelogram, whose sides lean by half of its height.
pub(crate) fn is_slanted(node: &Node) -> bool {
    matches!(
        registry::resolve_node(node),
        Some(Kind::LeanRight | Kind::LeanLeft | Kind::Trapezoid | Kind::InvTrapezoid)
    )
}

/// Stands for the diagram's id in a shape's markup, for the inline filter of a small shape. The
/// id is not known when a shape is drawn, so `node_svg` replaces it. It is not a valid identifier
/// character, so it cannot clash with an id.
const SVG_ID_TOKEN: &str = "{svg-id}";

/// What a shape is drawn from.
#[derive(Debug, Clone, Copy)]
pub struct ShapeInput<'a> {
    /// The node.
    pub node: &'a Node,
    /// The node's label, laid out at the node's wrapping width and before any minimum width is
    /// applied; `None` when the node has no label.
    pub label: Option<&'a LabelLayout>,
    /// The configuration the unified renderer reads: its sections, the globals and the theme's tokens.
    pub config: &'a Config<'a>,
    /// The direction the node is laid out in: the nearest ancestor's `dir`, else the diagram's.
    pub dir: Option<&'a str>,
}

/// A drawn shape.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeOutput {
    /// The shape's own elements, in the node's coordinates. They are the first children of the
    /// node's `<g>`, under the label.
    pub svg: String,
    /// Elements drawn over the label, after it: the separator and indicators of a collapsed group.
    /// They are the last children of the node's `<g>`.
    pub after_label: String,
    /// The translation of the label's `<g class="label">`, when the shape draws a label.
    pub label_offset: Option<Point>,
    /// The label as the shape draws it: the input label with the minimum width applied, if the
    /// shape applies one.
    pub label: Option<LabelLayout>,
    /// Further labels the shape draws in its own elements (the cells of an ER entity, the rows of a
    /// class box, the title and the rows of a `rectWithTitle`), which the font subsets of the
    /// diagram cover as they cover `label`.
    pub texts: Vec<LabelLayout>,
    /// Attributes the shape writes on the node's `<g>`, after its `data-look`, each with its
    /// leading space. Empty for shapes without roles.
    pub group_attributes: String,
    /// The box of the whole node group, in the node's coordinates.
    pub bbox: BBox,
    /// How edges meet the outline.
    pub intersect: Intersect,
    /// The box of the shape's own outline or elements, without its label: what `updateNodeBounds`
    /// reads from the element, which `intersect` uses as the node's size (a block's rectangle).
    pub element: BBox,
}

/// How an edge meets a node's outline: the reference's `node.intersect`.
#[derive(Debug, Clone, PartialEq)]
pub enum Intersect {
    /// `intersect-rect.js` on the node's box.
    Rect,
    /// `intersect-circle.js` with this radius.
    Circle {
        /// The radius.
        radius: f64,
    },
    /// `intersect-ellipse.js` with these radii.
    Ellipse {
        /// The horizontal radius.
        rx: f64,
        /// The vertical radius.
        ry: f64,
    },
    /// `intersect-polygon.js` with these points, in the shape's own coordinates as the handler
    /// passes them.
    Polygon {
        /// The polygon's points.
        points: Vec<Point>,
    },
    /// The cylinder's own intersect (`cylinder.ts`): the box, then the ellipse at the cap.
    Cylinder {
        /// The cap's horizontal radius.
        rx: f64,
        /// The cap's vertical radius.
        ry: f64,
    },
    /// The tilted cylinder's own intersect (`tiltedCylinder.ts`): the box, then the cap on its side.
    TiltedCylinder {
        /// The cap's horizontal radius.
        rx: f64,
        /// The cap's vertical radius.
        ry: f64,
    },
    /// A drawing at the node's center with a caption below it (the BPMN events, gateway and data
    /// shapes): edges meet the drawing's own outline, and an edge that would run through the
    /// caption, from below or at its height, ends at the caption's text.
    Captioned {
        /// How edges meet the drawing, whose box has `size`.
        outline: Box<Intersect>,
        /// The width and the height of the drawing.
        size: (f64, f64),
        /// The box of the caption's text, in the node's coordinates.
        caption: BBox,
    },
}

impl Intersect {
    /// The point where the line from the node's center towards `point` meets the outline, for a
    /// node at `node`, as the reference's intersect function computes it.
    #[must_use]
    pub fn intersect(&self, node: CenterBox, point: Point) -> Point {
        match self {
            Self::Rect => intersect::rect(node, point),
            Self::Circle { radius } => intersect::circle(node, *radius, point),
            Self::Ellipse { rx, ry } => intersect::ellipse(node, *rx, *ry, point),
            Self::Polygon { points } => intersect::polygon(node, points, point),
            Self::Cylinder { rx, ry } => intersect::cylinder(node, *rx, *ry, point),
            Self::TiltedCylinder { rx, ry } => intersect::tilted_cylinder(node, *rx, *ry, point),
            Self::Captioned {
                outline,
                size: (width, height),
                caption,
            } => intersect::past_caption(node, *caption, point).unwrap_or_else(|| {
                outline.intersect(CenterBox::new(node.x, node.y, *width, *height), point)
            }),
        }
    }
}

/// Lays out a node's label as `labelHelper` does before it draws the shape: the label text at
/// `width`, or else the node's wrapping width (`node.width || node.wrappingWidth ||
/// flowchart.wrappingWidth`). `None` when the shape draws no label.
///
/// # Errors
///
/// Returns an error for a shape name the registry does not know, or if a font cannot be
/// read.
pub fn node_label(
    node: &Node,
    config: &Config<'_>,
    width: Option<f64>,
    anchor: Anchor,
) -> Result<Option<LabelLayout>, RenderError> {
    // A group's label is measured whatever its cluster kind: `measureGroupLabel` runs `labelHelper`
    // on every subgraph, and the cluster kinds that paint no title (`noteGroup`, `divider`) still
    // size their group by it (`createGraph.ts` 42-59, 169-171). Such a group has no shape of its own.
    let kind = match registry::resolve_node(node) {
        Some(kind) => {
            if !kind.draws_label() {
                return Ok(None);
            }
            Some(kind)
        }
        None if node.is_group && clusters::is_cluster_kind(&node.shape) => None,
        None => return Err(unknown_shape(&node.shape)),
    };
    // `node.wrappingWidth` (the state diagram's `state.wrappingWidth`) before the flowchart's.
    let default_width = node
        .wrapping_width
        .unwrap_or(config.section.flowchart.wrapping_width);
    // The icon and image handlers set the node's width before they lay out the label: the icon
    // size or the image's width, at least the wrapping width.
    let wrapping_width = match kind {
        Some(Kind::Icon | Kind::IconCircle | Kind::IconRounded | Kind::IconSquare) => {
            icon::label_width(node, default_width)
        }
        Some(Kind::ImageSquare) => icon::image_label_width(node, default_width)?,
        // The hexagon and the cylinder narrow the node's own width before they lay out the label, and
        // the label wraps at the narrowed width (`hexagon.ts` 40-41, `cylinder.ts` 65-71).
        Some(Kind::Hexagon) => polygon::hexagon_wrap_width(node)
            .or(width)
            .or_else(|| node.width.filter(|width| *width != 0.0))
            .unwrap_or(default_width),
        Some(Kind::Cylinder) => cylinder::narrowed_width(node)
            .or(width)
            .or_else(|| node.width.filter(|width| *width != 0.0))
            .unwrap_or(default_width),
        // The title of a block stays on one line.
        Some(Kind::Embedded) => f64::INFINITY,
        _ => width
            .or_else(|| node.width.filter(|width| *width != 0.0))
            .unwrap_or(match kind {
                Some(Kind::BpmnAnnotation) => bpmn::ANNOTATION_WRAP,
                _ => default_width,
            }),
    };
    // The label's own style declarations: the wrap sees them, as `createText` does for nodes.
    let styles = util::label_styles(node);
    let declarations: Vec<String> = styles
        .split(';')
        .filter(|declaration| !declaration.is_empty())
        .map(str::to_owned)
        .collect();
    // `labelHelper` sanitizes the decoded label again when it draws it (`shapes/util.ts`), so the
    // label of an `@{ label }` node, which the DB did not sanitize, is sanitized here.
    let text = sanitize_text(&decode_entities(&node.label));
    let spec = LabelSpec {
        fonts: config.fonts.clone(),
        text: if kind.is_some_and(Kind::empties_label) {
            ""
        } else {
            &text
        },
        label_type: node.label_reading(),
        width: wrapping_width,
        is_node: true,
        add_background: node.icon.is_some() || node.img.is_some(),
        // The diagram's stylesheet decides where the lines of a node label start: the flowchart's
        // centers them (`.node .label text`), the state diagram's does not.
        anchor,
        wrap_in_style: true,
        styles: &declarations,
        font_size: if node.is_group {
            clusters::legend_size(config)
        } else {
            util::theme_number(&config.theme.font_size).unwrap_or(config.globals.font_size)
        },
        title: false,
    };
    // The reference's `labelHelper` takes the label's box from `text.getBBox()` (shapes/util.ts
    // 135-140), before `withMinWidth` widens it. That box is a float32 value. Group titles are
    // measured through the same `labelHelper` (createGraph.ts `measureGroupLabel`).
    // A mindmap's root titles the map; every other node label is body text in the regular face
    // (`docs/decisions/0023-the-default-rendering.md`).
    let laid_out = if node.node_type.as_deref() == Some("mindmapRoot") {
        label::layout_with(
            &spec,
            Some(ferrigura_text::FontWeight::Bold),
            ferrigura_text::FontStyle::Normal,
            true,
        )
    } else {
        label::layout_keeping_words(&spec)
    };
    laid_out.map(|mut label| {
        // A label with a background is measured as its group, which holds the background rectangle
        // (`createText.ts` 186-196, `labelHelper` 135-140): the box is the background's, two pixels
        // around the text on each side, not the text's.
        if let Some(background) = label.background {
            label.bbox = background;
        }
        label.bbox = label.bbox.browser();
        Some(label)
    })
}

/// The node's `<g>` for the diagram `svg_id`, positioned at its center, as `insertNode` and
/// `positionNode` leave it: the shape's elements, then the label; inside an `<a>` when the node
/// has a link (sanitized under strict security).
#[must_use]
pub fn node_svg(node: &Node, shape: &ShapeOutput, svg_id: &str, links: LinkForm) -> String {
    node_svg_with_security(node, shape, svg_id, links, false)
}

/// [`node_svg`], validating the node's link with [`guard_url`] (`loose` is
/// `securityLevel === 'loose'`).
#[must_use]
pub fn node_svg_with_security(
    node: &Node,
    shape: &ShapeOutput,
    svg_id: &str,
    links: LinkForm,
    loose: bool,
) -> String {
    let dom_id = ferrigura_syntax::url::resolve_url_entity_placeholders(&node.dom_id);
    node_svg_with_resolved(node, shape, svg_id, links, loose, &dom_id, None)
}

/// [`node_svg_with_security`] using an already-resolved, disambiguated `dom_id` (emitted verbatim
/// without a second placeholder decode) and an optional pre-remapped fragment link.
#[must_use]
pub(crate) fn node_svg_with_resolved(
    node: &Node,
    shape: &ShapeOutput,
    svg_id: &str,
    links: LinkForm,
    loose: bool,
    dom_id: &str,
    remapped_link: Option<&str>,
) -> String {
    let mut out = String::with_capacity(shape.svg.len() + shape.after_label.len() + 256);
    write_node_svg_with_resolved(
        &mut out,
        node,
        shape,
        svg_id,
        links,
        loose,
        dom_id,
        remapped_link,
    );
    out
}

/// Appends the SVG of a positioned node directly into `out`, avoiding intermediate allocations
/// for the node wrapper, label group, transform, and unreplaced shape markup.
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_node_svg_with_resolved(
    out: &mut String,
    node: &Node,
    shape: &ShapeOutput,
    svg_id: &str,
    links: LinkForm,
    loose: bool,
    dom_id: &str,
    remapped_link: Option<&str>,
) {
    let kind = registry::resolve_node(node);
    let shape_svg: std::borrow::Cow<'_, str> =
        if shape.svg.contains('{') && shape.svg.contains(SVG_ID_TOKEN) {
            let escaped_svg_id = escape(svg_id);
            let from = format!("filter:url(#{SVG_ID_TOKEN}-drop-shadow-small)");
            let to = format!("filter:url(#{escaped_svg_id}-drop-shadow-small)");
            std::borrow::Cow::Owned(shape.svg.replace(&from, &to))
        } else {
            std::borrow::Cow::Borrowed(&shape.svg)
        };
    let after_label = &shape.after_label;

    let raw_class = kind.map_or_else(|| util::node_classes(node), |kind| kind.group_class(node));
    let class = crate::common::resolve_entity_placeholders(&raw_class);
    let x = node.x.unwrap_or(0.0);
    let y = node.y.unwrap_or(0.0);
    let group_attributes = &shape.group_attributes;

    let address = link_address(node, remapped_link);
    let link = address.as_deref().map(|link| guard_url(link, loose));

    let push_transform = |out: &mut String| {
        out.push_str(" transform=\"translate(");
        push_number(out, x);
        out.push_str(", ");
        push_number(out, y);
        out.push_str(")\"");
    };
    let push_data_look = |out: &mut String| {
        out.push_str(" data-look=\"");
        escape_into(out, &node.look);
        out.push('"');
    };
    let push_title = |out: &mut String| {
        if let Some(tooltip) = node.tooltip.as_deref() {
            let resolved = crate::common::resolve_entity_placeholders(tooltip);
            out.push_str(" title=\"");
            escape_url_attr_into(out, &resolved);
            out.push('"');
        }
    };
    let push_id = |out: &mut String| {
        out.push_str("\" id=\"");
        escape_into(out, svg_id);
        out.push('-');
        escape_into(out, dom_id);
        out.push('"');
    };

    let mut close_anchor = false;
    match link {
        // The state diagram wraps a clicked node after its render (`stateRenderer-v3-unified.ts`
        // 80-133): the anchor has no transform, and the tooltip is on the anchor and on the node.
        Some(link) if links == LinkForm::PostRender => {
            close_anchor = true;
            write_anchor(out, link, None);
            push_title(out);
            out.push_str("><g class=\"");
            escape_into(out, &class);
            push_id(out);
            push_data_look(out);
            push_transform(out);
            push_title(out);
            out.push('>');
        }
        // With a link the `<a>` takes the look and the position, and the `<g>` the class and id.
        Some(link) => {
            close_anchor = true;
            write_anchor(out, link, node.link_target.as_deref());
            push_data_look(out);
            push_transform(out);
            out.push_str("><g class=\"");
            escape_into(out, &class);
            push_id(out);
            out.push_str(group_attributes);
            push_title(out);
            out.push('>');
        }
        None => {
            out.push_str("<g class=\"");
            escape_into(out, &class);
            push_id(out);
            push_data_look(out);
            out.push_str(group_attributes);
            push_transform(out);
            push_title(out);
            out.push('>');
        }
    }

    out.push_str(&shape_svg);
    if let (Some(label), Some(offset)) = (&shape.label, shape.label_offset) {
        let label_style = util::label_styles(node);
        let label_class = if kind == Some(Kind::Note) {
            "label noteLabel"
        } else {
            "label"
        };
        out.push_str("<g class=\"");
        out.push_str(label_class);
        out.push('"');
        let label_style_val = match kind {
            Some(Kind::CollapsedGroup) => Some(node.label_style.as_str()),
            Some(kind) if kind.sets_label_style() => Some(label_style.as_str()),
            _ => None,
        };
        if let Some(val) = label_style_val {
            out.push_str(" style=\"");
            escape_into(out, val);
            out.push('"');
        }
        out.push_str(" transform=\"translate(");
        push_number(out, offset.x);
        out.push_str(", ");
        push_number(out, offset.y);
        out.push_str(")\"><rect></rect>");
        label.write_svg_into(out, &util::node_text_style(&label_style));
        out.push_str("</g>");
    }
    out.push_str(after_label);
    out.push_str("</g>");
    if close_anchor {
        out.push_str("</a>");
    }
}

/// How a node with a link is written: the flowchart's anchor carries the node's transform, and the
/// state diagram's anchor wraps the node after the render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkForm {
    /// The flowchart's: `<a>` with the transform and the target.
    Flowchart,
    /// The state diagram's: `<a>` around the node, with the tooltip.
    PostRender,
}

/// The address that the link of a node opens; `remapped_link` replaces the author's.
fn link_address<'a>(
    node: &'a Node,
    remapped_link: Option<&'a str>,
) -> Option<std::borrow::Cow<'a, str>> {
    remapped_link.map(std::borrow::Cow::Borrowed).or_else(|| {
        node.link
            .as_deref()
            .map(ferrigura_syntax::url::resolve_url_entity_placeholders)
    })
}

/// Opens the start tag of a link, which the caller closes.
fn write_anchor(out: &mut String, link: &str, target: Option<&str>) {
    out.push_str("<a xlink:href=\"");
    escape_url_attr_into(out, link);
    out.push('"');
    if let Some(target) = target {
        out.push_str(" target=\"");
        escape_into(out, target);
        out.push('"');
    }
}

/// The start tag of a link beside the node's own one, for what a node with a link draws outside its
/// group (`crate::unified::embed`); `None` for a node without a link.
pub(crate) fn link_open(
    node: &Node,
    links: LinkForm,
    loose: bool,
    remapped_link: Option<&str>,
) -> Option<String> {
    let address = link_address(node, remapped_link)?;
    let target = node.link_target.as_deref();
    let mut out = String::new();
    write_anchor(
        &mut out,
        guard_url(&address, loose),
        target.filter(|_| links == LinkForm::Flowchart),
    );
    out.push('>');
    Some(out)
}

/// Draws a node's shape, as `insertNode` does with the shape's handler.
///
/// # Errors
///
/// Returns an error for a shape name the registry does not know.
pub fn draw(input: &ShapeInput<'_>) -> Result<ShapeOutput, RenderError> {
    let kind =
        registry::resolve_node(input.node).ok_or_else(|| unknown_shape(&input.node.shape))?;
    // The texts a class box or described state draws beside its label.
    let mut texts = Vec::new();
    let part = match kind {
        Kind::SquareRect => rect::square_rect(input),
        Kind::RoundedRect => rect::rounded_rect(input),
        Kind::Text => rect::text(input),
        Kind::LabelRect => rect::label_rect(input),
        Kind::Stadium => stadium::stadium(input),
        Kind::Circle => circle::circle(input),
        Kind::Ellipse => circle::ellipse(input),
        Kind::MindmapCircle => circle::mindmap_circle(input),
        Kind::DoubleCircle => circle::double_circle(input),
        Kind::Question => polygon::question(input),
        Kind::Hexagon => polygon::hexagon(input),
        Kind::LeanRight => polygon::lean_right(input),
        Kind::LeanLeft => polygon::lean_left(input),
        Kind::Trapezoid => polygon::trapezoid(input),
        Kind::InvTrapezoid => polygon::inv_trapezoid(input),
        Kind::Subroutine => polygon::subroutine(input),
        Kind::RectLeftInvArrow => polygon::rect_left_inv_arrow(input),
        Kind::Cylinder => cylinder::cylinder(input),
        Kind::FilledCircle => state::filled_circle(input),
        Kind::ForkJoin => state::fork_join(input),
        Kind::StateStart => state::state_start(input),
        Kind::StateEnd => state::state_end(input),
        Kind::Anchor => state::anchor(input),
        Kind::CollapsedGroup => collapsed_group::collapsed_group(input),
        Kind::RectWithTitle => {
            // The title and the rows are labels of the shape, so the font subsets cover them.
            let (part, title_and_rows) = rect_with_title::rect_with_title(input)?;
            texts = title_and_rows;
            part
        }
        Kind::Bang => arcs::bang(input),
        Kind::Cloud => arcs::cloud(input),
        Kind::BowTieRect => arcs::bow_tie_rect(input),
        Kind::CurvedTrapezoid => arcs::curved_trapezoid(input),
        Kind::HalfRoundedRectangle => arcs::half_rounded_rectangle(input),
        Kind::CurlyBraceLeft => braces::curly_brace_left(input),
        Kind::CurlyBraceRight => braces::curly_brace_right(input),
        Kind::CurlyBraces => braces::curly_braces(input),
        Kind::Folder => containers::folder(input),
        Kind::Bucket => containers::bucket(input),
        Kind::Browser => containers::browser(input),
        Kind::Console => containers::console(input),
        Kind::Datastore => rects::datastore(input),
        Kind::Note => rects::note(input),
        Kind::DividedRectangle => rects::divided_rectangle(input),
        Kind::Card => rects::card(input),
        Kind::Choice => symbols::choice(input),
        Kind::Hourglass => symbols::hourglass(input),
        Kind::FlippedTriangle => symbols::flipped_triangle(input),
        Kind::CrossedCircle => symbols::crossed_circle(input),
        Kind::Person => person::person(input),
        Kind::LightningBolt => polygon::lightning_bolt(input),
        Kind::LinedCylinder => cylinder::lined_cylinder(input),
        Kind::TiltedCylinder => cylinder::tilted_cylinder(input),
        Kind::LinedWaveEdgedRect => wave::lined_wave_edged_rect(input),
        Kind::WaveEdgedRectangle => wave::wave_edged_rectangle(input),
        Kind::MultiWaveEdgedRectangle => wave::multi_wave_edged_rectangle(input),
        Kind::TaggedWaveEdgedRectangle => wave::tagged_wave_edged_rectangle(input),
        Kind::WaveRectangle => wave::wave_rectangle(input),
        Kind::MultiRect => decorated::multi_rect(input),
        Kind::ShadedProcess => decorated::shaded_process(input),
        Kind::SlopedRect => decorated::sloped_rect(input),
        Kind::TaggedRect => decorated::tagged_rect(input),
        Kind::WindowPane => decorated::window_pane(input),
        Kind::TrapezoidalPentagon => polygon::trapezoidal_pentagon(input),
        Kind::Triangle => polygon::triangle(input),
        Kind::Icon => icon::icon(input),
        Kind::IconSquare => icon::icon_square(input),
        Kind::IconRounded => icon::icon_rounded(input),
        Kind::IconCircle => icon::icon_circle(input),
        Kind::ImageSquare => icon::image_square(input)?,
        Kind::BpmnStart => bpmn::start(input),
        Kind::BpmnIntermediate => bpmn::intermediate(input),
        Kind::BpmnBoundary => bpmn::boundary(input),
        Kind::BpmnEnd => bpmn::end(input),
        Kind::BpmnGateway => bpmn::gateway(input),
        Kind::BpmnActivity => bpmn::activity(input),
        Kind::BpmnData => bpmn::data_object(input),
        Kind::BpmnDataStore => bpmn::data_store(input),
        Kind::BpmnAnnotation => bpmn::annotation(input),
        Kind::ErBox => return er_box::er_box(input),
        Kind::Embedded => {
            let (part, more) = embedded::embedded(input)?;
            texts = more;
            part
        }
        Kind::Composite => composite::composite(input),
        Kind::ClassBox => {
            let class_box::ClassBoxOutput { part, texts: rows } = class_box::class_box(input)?;
            texts = rows;
            part
        }
    };
    // The node group's box is the shape's and the label's together. The label group's box is the
    // text's own box moved by the label's offset: the box widened to the minimum width (which
    // sizes the label) is not in the DOM, so the input's box is the one that counts.
    let mut bbox = part.bbox;
    if let Some(offset) = part.label_offset {
        let text = input
            .label
            .or(part.label.as_ref())
            .map_or_else(BBox::default, |label| label.bbox);
        bbox = bbox.union(text.translate(offset.x, offset.y));
    }
    Ok(ShapeOutput {
        element: part.bbox,
        svg: part.svg,
        after_label: part.after_label,
        label_offset: part.label_offset,
        label: part.label,
        group_attributes: role_attribute(input, kind),
        bbox,
        intersect: part.intersect,
        texts,
    })
}

/// Whether a node is drawn as a decision: the diamond (`question`) of the registry.
#[must_use]
pub fn is_decision(node: &Node) -> bool {
    !node.is_group && registry::resolve_node(node) == Some(Kind::Question)
}

/// Whether the node uses the straight-sided stadium outline.
pub(crate) fn is_stadium(node: &Node) -> bool {
    registry::resolve_node(node) == Some(Kind::Stadium)
}

/// How the TALA layout sees a node's outline.
#[cfg_attr(not(feature = "tala"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TalaPorts {
    /// TALA reads the node's own rectangle and places ports on it.
    Own,
    /// TALA lays the node out with the policy of this name, its own for the diamond, the circle,
    /// the cylinder and the hexagon. The shape is drawn again to fill the box TALA returns, as
    /// far as its proportions allow, and the edge ends move onto the drawn outline after routing.
    Outline(&'static str),
    /// A symbol of its own fixed size, such as a junction, a fork bar or an icon. It keeps that
    /// size at the center of the box TALA returns, and the edges continue from the box to its
    /// outline.
    Symbol(&'static str),
}

/// The TALA port policy for a node, by the shape names `ferrigura-tala` reads. A shape without a
/// matching policy is laid out as its bounding box, as TALA does for D2's shapes without one.
#[cfg_attr(not(feature = "tala"), allow(dead_code))]
pub(crate) fn tala_ports(node: &Node) -> TalaPorts {
    match registry::resolve_node(node) {
        Some(Kind::SquareRect | Kind::RoundedRect)
            if matches!(
                node.shape.as_str(),
                "rect" | "rectangle" | "squareRect" | "rounded" | "roundedRect"
            ) =>
        {
            TalaPorts::Own
        }
        None => TalaPorts::Own,
        Some(Kind::SquareRect | Kind::RoundedRect) => TalaPorts::Outline("rect"),
        // TALA rounds its ports to whole pixels, which can leave a diamond's tip a pixel short.
        Some(Kind::Question) => TalaPorts::Outline("diamond"),
        Some(Kind::Circle) => TalaPorts::Outline("circle"),
        Some(Kind::Cylinder) => TalaPorts::Outline("cylinder"),
        Some(Kind::Hexagon) => TalaPorts::Outline("hexagon"),
        // TALA traces an ellipse for an oval, inside the straight-sided stadium.
        Some(Kind::Stadium) => TalaPorts::Outline("stadium"),
        // The ellipse is the outline TALA traces for an oval.
        Some(Kind::Ellipse) => TalaPorts::Outline("oval"),
        Some(Kind::DoubleCircle | Kind::MindmapCircle) => TalaPorts::Outline("circle"),
        // The symbols draw no label: Mermaid 13 never draws them larger than measured.
        Some(Kind::FilledCircle | Kind::StateStart | Kind::StateEnd | Kind::CrossedCircle) => {
            TalaPorts::Symbol("circle")
        }
        Some(Kind::Choice) => TalaPorts::Symbol("diamond"),
        // An icon or an image takes the size of its asset.
        Some(
            Kind::Icon
            | Kind::IconCircle
            | Kind::IconRounded
            | Kind::IconSquare
            | Kind::ImageSquare,
        ) => TalaPorts::Symbol("rect"),
        Some(Kind::ForkJoin | Kind::Anchor | Kind::Hourglass | Kind::LightningBolt) => {
            TalaPorts::Symbol("rect")
        }
        // The drawing of a BPMN event, gateway or data shape has a fixed size, with its caption
        // below it.
        Some(
            Kind::BpmnStart
            | Kind::BpmnIntermediate
            | Kind::BpmnBoundary
            | Kind::BpmnEnd
            | Kind::BpmnGateway
            | Kind::BpmnData
            | Kind::BpmnDataStore,
        ) => TalaPorts::Symbol("rect"),
        Some(Kind::LinedCylinder) => TalaPorts::Outline("cylinder"),
        Some(_) => TalaPorts::Outline("rect"),
    }
}

/// Whether the node draws a basic process box.
pub(crate) fn is_process_rect(node: &Node) -> bool {
    matches!(
        registry::resolve_node(node),
        Some(Kind::SquareRect | Kind::RoundedRect)
    )
}

/// The `data-role` of a node, with its leading space: the meaning its shape carries, which the
/// style sheet colors (`docs/decisions/0023-the-default-rendering.md`). Empty for a shape without
/// a role.
fn role_attribute(input: &ShapeInput<'_>, kind: Kind) -> String {
    match input.node.flowchart_style {
        crate::unified::data::FlowchartStyle::Process => {
            return " data-flow-style=\"process\"".to_owned();
        }
        crate::unified::data::FlowchartStyle::Start => {
            return " data-role=\"terminal\" data-flow-style=\"start\"".to_owned();
        }
        _ => {}
    }
    let role = match (input.config.section.roles, kind) {
        (Roles::Flowchart, Kind::Stadium | Kind::Circle | Kind::Ellipse | Kind::DoubleCircle)
        | (Roles::State, Kind::StateStart | Kind::StateEnd) => Role::Terminal,
        (Roles::Flowchart, Kind::Question) | (Roles::State, Kind::Choice) => Role::Decision,
        (Roles::Flowchart, Kind::Cylinder) => Role::Data,
        (Roles::State, Kind::ForkJoin) => Role::Junction,
        (Roles::Class, Kind::ClassBox) => {
            match input.node.class.as_ref().and_then(class_box::role) {
                Some(role) => role,
                None => return String::new(),
            }
        }
        _ => return String::new(),
    };
    format!(" data-role=\"{}\"", role.name())
}

/// The error for a shape name that the registry does not know.
fn unknown_shape(name: &str) -> RenderError {
    RenderError::Options(format!("No such shape: {name}. Please check your syntax."))
}

#[cfg(test)]
mod tests {
    use ferrigura_model::config::MermaidConfig;

    use super::test_support::{draw_box, node, theme};
    use super::*;
    use crate::unified::Fixture;

    fn group_of(node: &Node, shape: &ShapeOutput) -> String {
        node_svg(node, shape, "svg-id", LinkForm::Flowchart)
    }

    #[test]
    fn flowchart_boxes_leave_the_same_room_above_and_below_the_label() {
        use crate::unified::data::FlowchartStyle;

        for height in [22.0, 44.0] {
            let label = LabelLayout::of_box(BBox::new(-60.0, 0.0, 120.0, height));
            for name in ["squareRect", "subroutine", "h-cyl", "bow-rect"] {
                let mut node = node(name, "neo");
                node.flowchart_style = if name == "squareRect" {
                    FlowchartStyle::Process
                } else {
                    FlowchartStyle::Other
                };
                let bounds = draw_box(&node, &label).bbox;
                assert!(
                    (bounds.height - height - 24.0).abs() < 1e-6,
                    "{name}: {bounds:?}"
                );
            }
        }
    }

    #[test]
    fn a_node_group_takes_the_reference_class_id_look_and_position() {
        let mut node = node("f-circ", "neo");
        node.dom_id = "flowchart-A-0".to_owned();
        node.css_classes = "default".to_owned();
        node.x = Some(10.0);
        node.y = Some(-4.5);
        let shape = draw_box(&node, &LabelLayout::of_box(BBox::default()));
        let svg = group_of(&node, &shape);
        assert!(
            svg.starts_with(
                "<g class=\"node default\" id=\"svg-id-flowchart-A-0\" data-look=\"neo\" transform=\"translate(10, -4.5)\">"
            ),
            "{svg}"
        );
        assert!(svg.ends_with("</g>"), "{svg}");
    }

    #[test]
    fn a_labeled_node_writes_its_label_group_after_the_shape() {
        let mut node = node("squareRect", "neo");
        node.dom_id = "flowchart-A-0".to_owned();
        node.label = "A".to_owned();
        let shape = draw_box(
            &node,
            &LabelLayout::of_box(BBox::new(-60.0, 0.0, 120.0, 17.0)),
        );
        let svg = group_of(&node, &shape);
        assert!(svg.contains("<rect class=\"basic label-container\" style=\"\" rx=\"8\" ry=\"8\" x=\"-76\" y=\"-20.5\" width=\"152\" height=\"41\"/><g class=\"label\" style=\"\" transform=\"translate(0, -8.5)\"><rect></rect>"), "{svg}");
    }

    #[test]
    fn a_linked_node_wraps_its_group_in_an_anchor_that_takes_the_position() {
        let mut node = node("f-circ", "neo");
        node.dom_id = "flowchart-A-0".to_owned();
        node.link = Some("https://example.com/a?x=1&y=2".to_owned());
        node.link_target = Some("_blank".to_owned());
        node.tooltip = Some("Open".to_owned());
        node.x = Some(0.0);
        node.y = Some(0.0);
        let shape = draw_box(&node, &LabelLayout::of_box(BBox::default()));
        let svg = group_of(&node, &shape);
        assert!(
            svg.starts_with(
                "<a xlink:href=\"https://example.com/a?x=1&amp;y=2\" target=\"_blank\" data-look=\"neo\" transform=\"translate(0, 0)\"><g class=\"node default\" id=\"svg-id-flowchart-A-0\" title=\"Open\">"
            ),
            "{svg}"
        );
        assert!(svg.ends_with("</g></a>"), "{svg}");
    }

    #[test]
    fn a_shape_without_a_label_has_no_label_group() {
        let node = node("stateStart", "neo");
        let shape = draw_box(&node, &LabelLayout::of_box(BBox::default()));
        assert_eq!(shape.label, None);
        assert!(!group_of(&node, &shape).contains("class=\"label\""));
    }

    #[test]
    fn the_label_of_a_shape_without_one_is_none_without_laying_it_out() {
        // `node_label` returns before the label layout for these shapes, so it runs without the
        // layout of `label`.
        let fixture = Fixture::new(MermaidConfig::default(), &theme());
        let config = fixture.config();
        for shape in ["f-circ", "fork", "sm-circ", "fr-circ", "anchor"] {
            let node = node(shape, "neo");
            assert_eq!(
                node_label(&node, &config, None, Anchor::Middle).expect("known"),
                None,
                "{shape}"
            );
        }
    }

    /// `shapes/util.ts` sanitizes the decoded label when it draws it, as DOMPurify writes a `<` that
    /// starts no tag as `&lt;`, which the plain-text split then reads as `<`. A label that already
    /// holds `&lt;` (the DB's output) is still drawn as `<`, and so is a raw `<11` (an `@{ label }`
    /// node, which the DB leaves as it is): `nightly-check/v2/03-should-render-raw-strings`.
    #[test]
    fn a_node_label_is_sanitized_and_decoded_as_it_is_drawn() {
        let fixture = Fixture::new(MermaidConfig::default(), &theme());
        let config = fixture.config();
        for (text, shown_as) in [("<11", "<11"), ("&lt;11", "<11")] {
            let mut node = node("squareRect", "neo");
            node.label = text.to_owned();
            let label = node_label(&node, &config, None, Anchor::Middle)
                .expect("known")
                .expect("a label");
            let shown: String = label
                .lines
                .iter()
                .flat_map(|line| &line.runs)
                .map(|run| run.text.as_str())
                .collect();
            assert_eq!(shown, shown_as, "label {text:?}");
        }
    }

    #[test]
    fn an_unknown_shape_is_an_error_as_no_such_shape_is_in_the_reference() {
        let fixture = Fixture::new(MermaidConfig::default(), &theme());
        let config = fixture.config();
        let node = node("no-such-shape", "neo");
        let error = node_label(&node, &config, None, Anchor::Middle).expect_err("unknown");
        assert!(
            error.to_string().contains("No such shape: no-such-shape"),
            "{error}"
        );
    }

    #[test]
    fn node_svg_sanitizes_unsafe_links_by_default_and_respects_loose_mode() {
        for form in [LinkForm::Flowchart, LinkForm::PostRender] {
            for unsafe_url in [
                "javascript:alert(1)",
                "vbscript:msgbox(1)",
                "data:text/html,<script>alert(1)</script>",
                "&#106;avascript:alert(1)",
                "javascript&colon;alert(1)",
                "%6aavascript:alert(1)",
            ] {
                let mut node = node("f-circ", "neo");
                node.dom_id = "flowchart-A-0".to_owned();
                node.link = Some(unsafe_url.to_owned());
                let shape = draw_box(&node, &LabelLayout::of_box(BBox::default()));
                let svg = node_svg(&node, &shape, "svg-id", form);
                assert!(
                    svg.contains("xlink:href=\"about:blank\""),
                    "form={form:?} url={unsafe_url:?}: {svg}"
                );
            }

            let mut encoded_node = node("f-circ", "neo");
            encoded_node.dom_id = "flowchart-A-0".to_owned();
            encoded_node.link = Some("https://example.com/files?q=A%26B".to_owned());
            let encoded_shape = draw_box(&encoded_node, &LabelLayout::of_box(BBox::default()));
            let encoded_svg = node_svg(&encoded_node, &encoded_shape, "svg-id", form);
            assert!(
                encoded_svg.contains("xlink:href=\"https://example.com/files?q=A%26B\""),
                "form={form:?}: {encoded_svg}"
            );

            let mut loose_node = node("f-circ", "neo");
            loose_node.dom_id = "flowchart-A-0".to_owned();
            loose_node.link = Some("javascript:alert(1)".to_owned());
            let shape = draw_box(&loose_node, &LabelLayout::of_box(BBox::default()));
            let loose_svg = node_svg_with_security(&loose_node, &shape, "svg-id", form, true);
            assert!(
                loose_svg.contains("xlink:href=\"javascript:alert(1)\""),
                "form={form:?}: {loose_svg}"
            );
        }

        // `{svg-id}` substitution only rewrites the generated drop-shadow filter and must never
        // mutate validated `<image href="...">` URLs in `after_label`.
        let mut image_node = node("imageSquare", "neo");
        image_node.dom_id = "flowchart-IMG-0".to_owned();
        image_node.img = Some("{svg-id}:alert(1)".to_owned());
        image_node.asset_width = Some(48.0);
        image_node.asset_height = Some(48.0);
        let image_shape = draw_box(&image_node, &LabelLayout::of_box(BBox::default()));
        let image_svg = node_svg(&image_node, &image_shape, "javascript", LinkForm::Flowchart);
        assert!(
            image_svg.contains("<image href=\"{svg-id}:alert(1)\""),
            "{image_svg}"
        );
        assert!(
            !image_svg.contains("href=\"javascript:alert(1)\""),
            "{image_svg}"
        );

        // Decoded quotes in `stroke-width` are XML-escaped on stacked rectangles (`st-rect`).
        let mut stacked = node("st-rect", "neo");
        stacked.dom_id = "flowchart-STACK-0".to_owned();
        stacked.css_styles = vec!["stroke-width:2ﬂ°quot¶ßx".to_owned()];
        let stacked_shape = draw_box(&stacked, &LabelLayout::of_box(BBox::default()));
        let stacked_svg = node_svg(&stacked, &stacked_shape, "svg-id", LinkForm::Flowchart);
        assert!(
            stacked_svg.contains("stroke-width=\"2&quot;x\""),
            "{stacked_svg}"
        );

        // Special XML characters in `svg_id` are escaped in the substituted drop-shadow filter.
        let mut start_node = node("stateStart", "neo");
        start_node.dom_id = "state-root_start-0".to_owned();
        let start_shape = draw_box(&start_node, &LabelLayout::of_box(BBox::default()));
        let start_svg = node_svg(&start_node, &start_shape, "a\"&<>", LinkForm::Flowchart);
        assert!(
            start_svg.contains("filter:url(#a&quot;&amp;&lt;&gt;-drop-shadow-small)"),
            "{start_svg}"
        );
    }

    // TALA places the ports of its own rectangles on the box; every other shape is laid out by
    // the policy of its outline, and a symbol keeps its own size.
    #[test]
    fn tala_reads_each_shape_by_its_own_box_its_outline_or_its_symbol() {
        let ports = |shape: &str| tala_ports(&node(shape, "classic"));
        for shape in ["rect", "rectangle", "squareRect", "rounded", "roundedRect"] {
            assert_eq!(ports(shape), TalaPorts::Own, "{shape}");
        }
        // The state diagram's rounded `rect` keeps its own box.
        let mut rounded = node("rect", "classic");
        (rounded.rx, rounded.ry) = (Some(5.0), Some(5.0));
        assert_eq!(registry::resolve_node(&rounded), Some(Kind::RoundedRect));
        assert_eq!(tala_ports(&rounded), TalaPorts::Own);
        // A name the registry does not know is laid out as its bounding box.
        assert_eq!(ports("no-such-shape"), TalaPorts::Own);
        for (shape, expected) in [
            // The aliases of the rectangles are laid out by the rectangle's policy.
            ("proc", TalaPorts::Outline("rect")),
            ("event", TalaPorts::Outline("rect")),
            ("state", TalaPorts::Outline("rect")),
            ("diamond", TalaPorts::Outline("diamond")),
            ("circle", TalaPorts::Outline("circle")),
            ("dbl-circ", TalaPorts::Outline("circle")),
            ("mindmapCircle", TalaPorts::Outline("circle")),
            ("cyl", TalaPorts::Outline("cylinder")),
            ("lin-cyl", TalaPorts::Outline("cylinder")),
            ("hex", TalaPorts::Outline("hexagon")),
            ("stadium", TalaPorts::Outline("stadium")),
            ("doc", TalaPorts::Outline("rect")),
            ("bucket", TalaPorts::Outline("rect")),
            ("h-cyl", TalaPorts::Outline("rect")),
            ("f-circ", TalaPorts::Symbol("circle")),
            ("sm-circ", TalaPorts::Symbol("circle")),
            ("fr-circ", TalaPorts::Symbol("circle")),
            ("cross-circ", TalaPorts::Symbol("circle")),
            ("choice", TalaPorts::Symbol("diamond")),
            ("icon", TalaPorts::Symbol("rect")),
            ("iconCircle", TalaPorts::Symbol("rect")),
            ("iconRounded", TalaPorts::Symbol("rect")),
            ("iconSquare", TalaPorts::Symbol("rect")),
            ("imageSquare", TalaPorts::Symbol("rect")),
            ("fork", TalaPorts::Symbol("rect")),
            ("anchor", TalaPorts::Symbol("rect")),
            ("hourglass", TalaPorts::Symbol("rect")),
            ("bolt", TalaPorts::Symbol("rect")),
            ("bpmn-start", TalaPorts::Symbol("rect")),
            ("bpmn-intermediate", TalaPorts::Symbol("rect")),
            ("bpmn-boundary", TalaPorts::Symbol("rect")),
            ("bpmn-end", TalaPorts::Symbol("rect")),
            ("bpmn-gateway", TalaPorts::Symbol("rect")),
            ("bpmn-data", TalaPorts::Symbol("rect")),
            ("bpmn-data-store", TalaPorts::Symbol("rect")),
            ("bpmn-activity", TalaPorts::Outline("rect")),
            ("bpmn-annotation", TalaPorts::Outline("rect")),
        ] {
            assert_eq!(ports(shape), expected, "{shape}");
        }
    }
}
