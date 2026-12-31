//! The node of an embedded diagram (`crate::unified::embed`): the frame with the title's band around
//! the panel that the drawing stands on, or the box of a folded block, which shows the title and the
//! type of the diagram it holds. The panel and the drawing are painted beside the nodes of the host.

use super::util::{self, Part, attribute, styles2string};
use super::{Intersect, ShapeInput};
use crate::RenderError;
use crate::style::NODE_RADIUS;
use crate::svg::number;
use crate::unified::embed::{self, Content, INSET, TITLE_PADDING};
use crate::unified::geom::{BBox, Point};
use crate::unified::label::{self, Anchor, LabelLayout, LabelSpec};

/// The room at the left and the right of the widest row of a folded block.
const FOLDED_SIDE: f64 = 16.0;

/// The room above and below the row with the type of a folded block.
const ROW_PADDING: f64 = 8.0;

/// The corner radius of a folded block.
const FOLDED_RADIUS: f64 = 2.0;

/// The corner marks of a folded block: their distance from the border and the length of an arm.
const CORNER: (f64, f64) = (4.0, 9.0);

/// The size of the picture beside the type, and its distance from it.
const PICTURE: (f64, f64) = (14.4, 12.8);

/// See [`PICTURE`].
const PICTURE_GAP: f64 = 6.0;

/// The type of a folded block is set in capitals of this size with this letter spacing.
const TYPE_SIZE: f64 = 10.0;

/// See [`TYPE_SIZE`].
const TYPE_SPACING: f64 = 0.65;

/// The frame of a block, or the box of a folded one with the texts it draws beside its label.
///
/// # Errors
///
/// Returns an error if a font cannot be read.
pub(super) fn embedded(input: &ShapeInput<'_>) -> Result<(Part, Vec<LabelLayout>), RenderError> {
    let label = (!input.node.label.is_empty()).then(|| util::label_helper(input, true));
    match &input.node.block {
        Some(Content::Folded(kind)) => folded(input, label, kind),
        _ => Ok((frame(input, label), Vec::new())),
    }
}

/// The outline of the node: the rectangle `size` with the author's declarations after `base`.
fn outline(size: (f64, f64), radius: f64, base: &str, style: &str) -> (String, BBox) {
    let (width, height) = size;
    let bbox = BBox::new(-width / 2.0, -height / 2.0, width, height);
    let svg = format!(
        "<rect class=\"basic label-container\"{} rx=\"{radius}\" ry=\"{radius}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
        attribute("style", &format!("{base}{style}")),
        number(bbox.x),
        number(bbox.y),
        number(width),
        number(height),
        radius = number(radius),
    );
    (svg, bbox)
}

/// The frame around the panel, with the title's band at its top.
fn frame(input: &ShapeInput<'_>, label: Option<LabelLayout>) -> Part {
    let node = input.node;
    let title = label.as_ref().map(|label| label.bbox).unwrap_or_default();
    let (inner_width, inner_height) = embed::content_size(node);
    let width = (inner_width.max(title.width) + 2.0 * INSET).max(node.width.unwrap_or(0.0));
    let height = (embed::band(title.height) + inner_height + INSET).max(node.height.unwrap_or(0.0));
    let (svg, bbox) = outline((width, height), NODE_RADIUS, "", &styles2string(node).node);
    Part {
        label_offset: label
            .is_some()
            .then(|| Point::new(0.0, bbox.y + TITLE_PADDING)),
        label,
        ..Part::without_label(svg, bbox, Intersect::Rect)
    }
}

/// The box of a folded block: the title over a divider, and below it a small picture of a diagram
/// beside the type of the one it holds. The marks at the corners set it apart from a node.
fn folded(
    input: &ShapeInput<'_>,
    label: Option<LabelLayout>,
    kind: &str,
) -> Result<(Part, Vec<LabelLayout>), RenderError> {
    let node = input.node;
    let styles = styles2string(node);
    let kind = kind.to_uppercase();
    let declarations = [format!("font-size:{TYPE_SIZE}px")];
    let text = label::layout(&LabelSpec {
        fonts: input.config.fonts.clone(),
        text: &kind,
        label_type: ferrigura_model::flowchart::LabelType::Text,
        width: f64::INFINITY,
        is_node: true,
        anchor: Anchor::Start,
        wrap_in_style: true,
        add_background: false,
        styles: &declarations,
        font_size: TYPE_SIZE,
        title: false,
    })?;
    let title = label.as_ref().map(|label| label.bbox).unwrap_or_default();
    let mut row_width = PICTURE.0;
    if !kind.is_empty() {
        row_width += PICTURE_GAP + text.bbox.width + kind.chars().count() as f64 * TYPE_SPACING;
    }
    let row_height = text.bbox.height.max(PICTURE.1);
    let width = (title.width.max(row_width) + 2.0 * FOLDED_SIDE).max(node.width.unwrap_or(0.0));
    let height = (title.height + 2.0 * TITLE_PADDING + row_height + 2.0 * ROW_PADDING)
        .max(node.height.unwrap_or(0.0));
    let (mut svg, bbox) = outline(
        (width, height),
        FOLDED_RADIUS,
        "fill:none;filter:none;rx:2px;ry:2px;",
        &styles.node,
    );

    let stroke = util::style_value(&styles, "stroke")
        .filter(|stroke| !stroke.is_empty())
        .unwrap_or_else(|| "var(--nodeBorder)".to_owned());
    let line = |width: f64| {
        attribute(
            "style",
            &format!("fill:none;stroke:{stroke};stroke-width:{width}"),
        )
    };
    // The marks are lines and polylines, which no rule for the shapes of a node reaches.
    let points = |points: &[(f64, f64)]| {
        util::points_attribute(
            &points
                .iter()
                .map(|&(x, y)| Point::new(x, y))
                .collect::<Vec<_>>(),
        )
    };
    let (inset, arm) = CORNER;
    svg.push_str("<g class=\"fold-marks\">");
    for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
        // `(sx, sy)` points from the corner into the box.
        let (x, y) = (-sx * (width / 2.0 - inset), -sy * (height / 2.0 - inset));
        svg.push_str(&format!(
            "<polyline points=\"{}\"{}/>",
            points(&[(x, y + sy * arm), (x, y), (x + sx * arm, y)]),
            line(1.6),
        ));
    }
    let divider = bbox.y + title.height + 2.0 * TITLE_PADDING;
    svg.push_str(&format!(
        "<line x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\" stroke-opacity=\"0.55\"{}/>",
        number(bbox.x + FOLDED_SIDE),
        number(bbox.x + width - FOLDED_SIDE),
        line(1.0),
        y = number(divider),
    ));
    let center = (divider + bbox.y + height) / 2.0;
    let left = -row_width / 2.0;
    let top = center - PICTURE.1 / 2.0;
    let boxed = |x: f64, y: f64, width: f64, height: f64| {
        points(&[
            (left + x, top + y),
            (left + x + width, top + y),
            (left + x + width, top + y + height),
            (left + x, top + y + height),
            (left + x, top + y),
        ])
    };
    let filled = attribute("style", &format!("fill:{stroke};stroke:none"));
    svg.push_str(&format!(
        "<polyline points=\"{}\"{thin}/><polyline points=\"{}\"{filled}/><polyline points=\"{}\"{filled}/><polyline points=\"{}\"{thin}/>",
        boxed(0.4, 0.4, 13.6, 12.0),
        boxed(2.4, 3.2, 3.6, 2.6),
        boxed(8.4, 7.0, 3.6, 2.6),
        points(&[
            (left + 6.0, top + 4.5),
            (left + 10.2, top + 4.5),
            (left + 10.2, top + 7.0),
        ]),
        thin = line(0.9),
    ));
    svg.push_str(&text.svg_parts(
        &format!("font-size:{TYPE_SIZE}px;letter-spacing:{TYPE_SPACING}px;opacity:0.75"),
        " class=\"label\"",
        &format!(
            " transform=\"translate({}, {})\"",
            number(left + PICTURE.0 + PICTURE_GAP - text.bbox.x),
            number(center - text.bbox.height / 2.0),
        ),
    ));
    svg.push_str("</g>");

    let part = Part {
        label_offset: label
            .is_some()
            .then(|| Point::new(0.0, bbox.y + TITLE_PADDING)),
        label,
        ..Part::without_label(svg, bbox, Intersect::Rect)
    };
    Ok((part, vec![text]))
}
