//! The polygon shapes: `question`, `hexagon`, `lean_right`, `lean_left`, `trapezoid`,
//! `inv_trapezoid`, `subroutine` and `rect_left_inv_arrow`. Ports of the handlers in `shapes/`
//! with their neo and classic padding. See `docs/diagrams/flowchart.md#shapes`.

use super::rough;
use super::util::{self, Part, attribute, label_helper, styles2string};
use super::{Intersect, ShapeInput};
use crate::svg::number;
use crate::unified::data::Node;
use crate::unified::geom::{BBox, Point};
use crate::unified::label::LabelLayout;

/// Decision shape (`question.ts`): a flat rhombus, wider than tall, around the label
/// (`docs/decisions/0023-the-default-rendering.md`). Its size is [`flat_diamond_size`]; the label
/// keeps its own width, not the node's minimum, which the rhombus sets as its least width instead.
/// It takes no size of its own.
pub(super) fn question(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let label = label_helper(input, true);
    let least_width = node.min_width.unwrap_or(0.0) + 2.0 * FLAT_DIAMOND_PAD_X;
    let (width, height) = flat_diamond_size(label.bbox.width, label.bbox.height, least_width);
    let points = flat_diamond_points(width, height);
    let styles = styles2string(node);
    let style = attribute_if(&styles.node);
    let svg = format!(
        "<polygon points=\"{}\" class=\"label-container\"{style}/>",
        util::points_attribute(&points),
    );
    let bbox = BBox::new(-width / 2.0, -height / 2.0, width, height);
    Part::with_centered_label(
        svg,
        bbox,
        Intersect::Polygon {
            points: points.to_vec(),
        },
        label,
    )
}

/// The room the default rendering's decision keeps at the left and the right of its label, beside
/// the room the slanted sides need.
pub(super) const FLAT_DIAMOND_PAD_X: f64 = 16.0;

/// The room above and below the label of the default rendering's decision: its height is twice the
/// label's and this.
pub(super) const FLAT_DIAMOND_PAD_Y: f64 = 26.0;

/// The width and the height of the default rendering's decision for a label of `width` by `height`.
///
/// A box of `w` by `h` centered in a rhombus of `W` by `H` fits when `w / W + h / H <= 1`. The
/// height is `2 h + 16`, so the label takes a little less than half of it; the width follows from
/// the fit for the label widened by [`FLAT_DIAMOND_PAD_X`] on each side, and is at least
/// `least_width`, so that a short label does not make a narrow decision.
#[must_use]
pub(super) fn flat_diamond_size(width: f64, height: f64, least_width: f64) -> (f64, f64) {
    let diamond_height = 2.0 * height + FLAT_DIAMOND_PAD_Y;
    let room = width + 2.0 * FLAT_DIAMOND_PAD_X;
    let diamond_width = room * diamond_height / (diamond_height - height);
    (diamond_width.max(least_width), diamond_height)
}

/// The corners of the default rendering's decision of `width` by `height`, around its center: the
/// top, the right, the bottom and the left tip.
#[must_use]
pub(super) fn flat_diamond_points(width: f64, height: f64) -> [Point; 4] {
    [
        Point::new(0.0, -height / 2.0),
        Point::new(width / 2.0, 0.0),
        Point::new(0.0, height / 2.0),
        Point::new(-width / 2.0, 0.0),
    ]
}

/// `hexagon.ts`: a hexagon whose sides are `m` long, with the label in it. The neo look pads the
/// height by 70 and the width by 32; the classic look pads both by the padding.
///
/// A node that already has a width and a height (a block of a block diagram, in its placed pass)
/// is narrowed first, and the label wraps at the narrowed width (`hexagon.ts` 40-41): the reference
/// writes the node's own width and height, so the label's wrap, the height and the width below all
/// read the narrowed values.
///
/// A node with a size along one side only, as the default rendering gives a node room for the
/// edges of its busiest side, takes that size as the least on that side, as the other shapes do:
/// the label keeps its own wrap, and the other side follows from the label. The reference's
/// arithmetic would read the missing side as zero, wrap the label at a negative width, one
/// character to a line, and draw the hexagon as narrow as its slanted sides.
pub(super) fn hexagon(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let pads = HexagonPads::of(node);
    let label = label_helper(input, false);
    let (width, height) = if let Some((preset_width, preset_height)) = pads.preset(node) {
        let height = nonzero(Some(preset_height)).unwrap_or(label.bbox.height) + pads.height;
        let m = height / pads.factor;
        let width = nonzero(Some(preset_width)).unwrap_or(label.bbox.width) + 2.0 * m + pads.width;
        (width, height)
    } else {
        let height = (label.bbox.height + pads.height).max(nonzero(node.height).unwrap_or(0.0));
        let m = height / pads.factor;
        let width =
            (label.bbox.width + 2.0 * m + pads.width).max(nonzero(node.width).unwrap_or(0.0));
        (width, height)
    };
    let m = height / pads.factor;
    let points = [
        Point::new(m, 0.0),
        Point::new(width - m, 0.0),
        Point::new(width, -height / 2.0),
        Point::new(width - m, -height),
        Point::new(m, -height),
        Point::new(0.0, -height / 2.0),
    ];
    polygon_part(input, label, &points, width, height)
}

/// The width at which a hexagon's label wraps, when the node has a width and a height to narrow it
/// (`hexagon.ts` 40-41, then `labelHelper`'s `node.width`); `None` for a node without both.
#[must_use]
pub(super) fn hexagon_wrap_width(node: &Node) -> Option<f64> {
    nonzero(Some(HexagonPads::of(node).preset(node)?.0))
}

/// The paddings of a hexagon, as `hexagon.ts` reads them: the factor of the side, the padding of
/// the height and the padding of the width.
struct HexagonPads {
    factor: f64,
    height: f64,
    width: f64,
}

impl HexagonPads {
    fn of(node: &Node) -> Self {
        if node.is_neo() {
            Self {
                factor: 3.5,
                height: 70.0,
                width: 32.0,
            }
        } else {
            Self {
                factor: 4.0,
                height: node.padding,
                width: node.padding,
            }
        }
    }

    /// The width and the height the reference writes into a node that has both before it lays out
    /// the label (`hexagon.ts` 40-45); `None` for a node without both. The arithmetic is in the
    /// reference's order, since the label's wrap compares against it.
    fn preset(&self, node: &Node) -> Option<(f64, f64)> {
        let (width, height) = (nonzero(node.width)?, nonzero(node.height)?);
        let m = height / self.factor;
        Some((width - 2.0 * m - self.width, height - self.height))
    }
}

/// The value when it is truthy in JavaScript: not zero and not NaN.
fn nonzero(value: Option<f64>) -> Option<f64> {
    value.filter(|value| *value != 0.0 && !value.is_nan())
}

/// `leanRight.ts`: a parallelogram leaning right, with the label in it.
pub(super) fn lean_right(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let pad_x = if node.is_neo() {
        2.0 * node.padding
    } else {
        node.padding
    };
    let label = label_helper(input, false);
    let (width, height) = slanted_size(&label, node, pad_x, node.padding);
    let lean = lean(node, width, height);
    let points = [
        Point::new(-lean, 0.0),
        Point::new(width, 0.0),
        Point::new(width + lean, -height),
        Point::new(0.0, -height),
    ];
    polygon_part(input, label, &points, width, height)
}

/// `leanLeft.ts`: a parallelogram leaning left, with the label in it.
pub(super) fn lean_left(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let pad_x = if node.is_neo() {
        2.0 * node.padding
    } else {
        node.padding
    };
    let label = label_helper(input, false);
    let (width, height) = slanted_size(&label, node, pad_x, node.padding);
    let lean = lean(node, width, height);
    let points = [
        Point::new(0.0, 0.0),
        Point::new(width + lean, 0.0),
        Point::new(width, -height),
        Point::new(-lean, -height),
    ];
    polygon_part(input, label, &points, width, height)
}

/// `trapezoid.ts`: a trapezoid wider at the bottom, with the label in it.
pub(super) fn trapezoid(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let pad_x = if node.is_neo() {
        2.0 * node.padding
    } else {
        node.padding
    };
    let label = label_helper(input, false);
    let (width, height) = slanted_size(&label, node, pad_x, node.padding);
    let lean = lean(node, width, height);
    let points = [
        Point::new(-lean, 0.0),
        Point::new(width + lean, 0.0),
        Point::new(width, -height),
        Point::new(0.0, -height),
    ];
    polygon_part(input, label, &points, width, height)
}

/// `invertedTrapezoid.ts`: a trapezoid wider at the top, with the label in it.
pub(super) fn inv_trapezoid(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let pad_x = if node.is_neo() {
        2.0 * node.padding
    } else {
        node.padding
    };
    let label = label_helper(input, false);
    let (width, height) = slanted_size(&label, node, 2.0 * pad_x, 2.0 * node.padding);
    let lean = lean(node, width, height);
    let points = [
        Point::new(0.0, 0.0),
        Point::new(width, 0.0),
        Point::new(width + lean, -height),
        Point::new(-lean, -height),
    ];
    polygon_part(input, label, &points, width, height)
}

/// `subroutine.ts`: a rectangle with a frame of 8 on each side, drawn as one polygon of ten
/// points, with the label in it.
pub(super) fn subroutine(input: &ShapeInput<'_>) -> Part {
    const FRAME_WIDTH: f64 = 8.0;
    let node = input.node;
    let (pad_x, pad_y) = if node.is_neo() {
        (28.0, 12.0)
    } else {
        (node.padding, node.padding)
    };
    let label = label_helper(input, false);
    let total_width = (label.bbox.width + 2.0 * FRAME_WIDTH + pad_x).max(node.width.unwrap_or(0.0));
    let total_height =
        (label.bbox.height + super::box_padding_y(node, pad_y)).max(node.height.unwrap_or(0.0));
    let width = total_width - 2.0 * FRAME_WIDTH;
    let height = total_height;
    let points = [
        Point::new(0.0, 0.0),
        Point::new(width, 0.0),
        Point::new(width, -height),
        Point::new(0.0, -height),
        Point::new(0.0, 0.0),
        Point::new(-FRAME_WIDTH, 0.0),
        Point::new(width + FRAME_WIDTH, 0.0),
        Point::new(width + FRAME_WIDTH, -height),
        Point::new(-FRAME_WIDTH, -height),
        Point::new(-FRAME_WIDTH, 0.0),
    ];
    polygon_part(input, label, &points, width, height)
}

/// `rectLeftInvArrow.ts`: a rectangle with a notch on the left, drawn as a path that rough.js
/// outlines at roughness 0. The notch is a quarter of the height deep, and the outline is moved
/// half of it to the right.
pub(super) fn rect_left_inv_arrow(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let styles = styles2string(node);
    let (pad_x, pad_y) = if node.is_neo() {
        (21.0, 12.0)
    } else {
        (node.padding, node.padding)
    };
    let label = label_helper(input, false);
    let label_width = label.bbox.width + if node.is_neo() { 2.0 * pad_x } else { pad_x };
    let height = (label.bbox.height + if node.is_neo() { 2.0 * pad_y } else { pad_y })
        .max(node.height.unwrap_or(0.0));
    let notch_width = height / 4.0;
    let width = label_width.max(node.width.unwrap_or(0.0) - notch_width);

    let x = -width / 2.0;
    let y = -height / 2.0;
    let notch = y / 2.0;
    let points = [
        Point::new(x + notch, y),
        Point::new(x, 0.0),
        Point::new(x + notch, -y),
        Point::new(-x, -y),
        Point::new(-x, y),
    ];
    let outline = rough::closed_polygon(&points, rough::Paint::BOTH);
    let path_style = util::path_style(node, &styles);
    let shift = -notch / 2.0;
    let svg = format!(
        "<g class=\"basic label-container outer-path\" transform=\"translate({},0)\">{}</g>",
        number(shift),
        rough::paths(
            &outline,
            Some(path_style.as_str()),
            &util::stroke_width(&styles)
        ),
    );
    let label_offset = Point::new(
        -notch / 2.0 - label.bbox.width / 2.0 - label.bbox.x,
        -(label.bbox.height / 2.0) - label.bbox.y,
    );
    let bbox = outline.bbox.translate(shift, 0.0);
    Part {
        svg,
        after_label: String::new(),
        bbox,
        intersect: Intersect::Polygon {
            points: points.to_vec(),
        },
        label_offset: Some(label_offset),
        label: Some(label),
    }
}

/// `lightningBolt.ts` (`bolt`): a zigzag bolt of 35 by 35 with a gap of 7 between its strokes. It
/// has no label. Its outline is moved up and to the left of its center.
pub(super) fn lightning_bolt(input: &ShapeInput<'_>) -> Part {
    const GAP: f64 = 7.0;
    let node = input.node;
    let styles = styles2string(node);
    let width = 35.0_f64.max(node.width.unwrap_or(0.0));
    let height = 35.0_f64.max(node.height.unwrap_or(0.0));
    let points = [
        Point::new(width, 0.0),
        Point::new(0.0, height + GAP / 2.0),
        Point::new(width - 2.0 * GAP, height + GAP / 2.0),
        Point::new(0.0, 2.0 * height),
        Point::new(width, height - GAP / 2.0),
        Point::new(2.0 * GAP, height - GAP / 2.0),
    ];
    let outline = rough::closed_polygon(&points, rough::Paint::BOTH);
    let style = util::path_style(node, &styles);
    let translate_x = -width / 2.0;
    let translate_y = -height;
    let svg = format!(
        "<g class=\"outer-path\" transform=\"translate({}, {})\">{}</g>",
        number(translate_x),
        number(translate_y),
        rough::paths(&outline, Some(style.as_str()), &util::stroke_width(&styles)),
    );
    Part::without_label(
        svg,
        outline.bbox.translate(translate_x, translate_y),
        Intersect::Polygon {
            points: points.to_vec(),
        },
    )
}

/// `trapezoidalPentagon.ts` (`notch-pent`): a rectangle whose top corners are cut in. The neo look
/// pads the label by 16 and 12; the classic look by the padding. The label sits at the default
/// centered offset.
pub(super) fn trapezoidal_pentagon(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let styles = styles2string(node);
    let (pad_x, pad_y) = if node.is_neo() {
        (16.0, 12.0)
    } else {
        (node.padding, node.padding)
    };
    let label = label_helper(input, false);
    let w = label.bbox.width + pad_x * 2.0;
    let h = label.bbox.height + pad_y * 2.0;
    let points = vec![
        Point::new((-w / 2.0) * 0.8, -h / 2.0),
        Point::new((w / 2.0) * 0.8, -h / 2.0),
        Point::new(w / 2.0, (-h / 2.0) * 0.6),
        Point::new(w / 2.0, h / 2.0),
        Point::new(-w / 2.0, h / 2.0),
        Point::new(-w / 2.0, (-h / 2.0) * 0.6),
    ];
    let outline = rough::closed_polygon(&points, rough::Paint::BOTH);
    let style = util::path_style(node, &styles);
    let svg = format!(
        "<g class=\"basic label-container outer-path\">{}</g>",
        rough::paths(&outline, Some(style.as_str()), &util::stroke_width(&styles)),
    );
    Part::with_centered_label(svg, outline.bbox, Intersect::Polygon { points }, label)
}

/// `triangle.ts` (`tri`): an isosceles triangle on a base as wide as its height, with the label
/// in the lower part. The neo look pads the width by twice the padding, the classic look by
/// the padding. Its outline is moved to sit centered on the node.
pub(super) fn triangle(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let styles = styles2string(node);
    let padding_x = if node.is_neo() {
        2.0 * node.padding
    } else {
        node.padding
    };
    let label = label_helper(input, false);
    let width = label.bbox.width + padding_x;
    let height = width + label.bbox.height;
    let points = [
        Point::new(0.0, 0.0),
        Point::new(height, 0.0),
        Point::new(height / 2.0, -height),
    ];
    let outline = rough::closed_polygon(&points, rough::Paint::BOTH);
    let style = util::path_style(node, &styles);
    let translate_x = -height / 2.0;
    let translate_y = height / 2.0;
    let svg = format!(
        "<g class=\"outer-path\" transform=\"translate({}, {})\">{}</g>",
        number(translate_x),
        number(translate_y),
        rough::paths(&outline, Some(style.as_str()), &util::stroke_width(&styles)),
    );
    // The label sits under the apex: its bottom is `padding` above the base's line, measured in
    // the SVG text box (`htmlLabels` off: the padding is not halved).
    let label_offset = Point::new(
        -(label.bbox.width / 2.0) - label.bbox.x,
        height / 2.0 - (label.bbox.height + node.padding - label.bbox.y),
    );
    Part {
        svg,
        after_label: String::new(),
        bbox: outline.bbox.translate(translate_x, translate_y),
        intersect: Intersect::Polygon {
            points: points.to_vec(),
        },
        label_offset: Some(label_offset),
        label: Some(label),
    }
}

/// The part of a polygon shape with its label at the centered offset: the polygon as
/// `insertPolygonShape` writes it, with the node's style when there is one.
fn polygon_part(
    input: &ShapeInput<'_>,
    label: LabelLayout,
    points: &[Point],
    width: f64,
    height: f64,
) -> Part {
    let styles = styles2string(input.node);
    let style = (!styles.node.is_empty()).then_some(styles.node.as_str());
    let (svg, bbox) = util::polygon_shape(points, width, height, style);
    Part::with_centered_label(
        svg,
        bbox,
        Intersect::Polygon {
            points: points.to_vec(),
        },
        label,
    )
}

/// The width and the height of a slanted shape (`leanRight.ts` 16-17, `trapezoid.ts`, `invertedTrapezoid.ts`):
/// the label's box with the paddings, and at least the node's own height, and its width less the height,
/// since a block that is placed takes the size its layout gave it. A node with neither size gets the
/// label's box, as the reference computes it with no node size.
fn slanted_size(label: &LabelLayout, node: &Node, pad_x: f64, pad_y: f64) -> (f64, f64) {
    let height = js_max(label.bbox.height + pad_y, node.height.unwrap_or(0.0));
    let width = js_max(label.bbox.width + pad_x, node.width.unwrap_or(0.0) - height);
    (width, height)
}

/// How far each slanted side leans beyond the `width` between them: half of the height, or less
/// where the node may not be as wide.
fn lean(node: &Node, width: f64, height: f64) -> f64 {
    let half = 3.0 * height / 6.0;
    node.widest
        .map_or(half, |widest| half.min((widest - width) / 2.0))
}

/// `Math.max` for two numbers: a NaN in either makes the result NaN, where `f64::max` keeps the other.
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// The ` style="…"` of a declaration list, when there is one.
fn attribute_if(style: &str) -> String {
    if style.is_empty() {
        String::new()
    } else {
        attribute("style", style)
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{draw_box, node};
    use super::*;
    use crate::unified::geom::CenterBox;
    use crate::unified::label::LabelLayout;

    // The bounding boxes of the polygon shapes for a 120 by 17 label, as their handlers compute
    // them (shapes-core.md §2.1).

    #[test]
    fn a_neo_hexagon_is_the_label_plus_the_neo_padding_on_each_side() {
        let label = LabelLayout::of_box(BBox::new(-60.0, 0.0, 120.0, 17.0));
        let shape = draw_box(&node("hexagon", "neo"), &label);
        // height 17 + 70 = 87; m = 87 / 3.5; width 120 + 2m + 32. The box is measured from the
        // path's coordinates as the browser reads them, so it is exact to float32 precision.
        let m = 87.0 / 3.5;
        let width = 120.0 + 2.0 * m + 32.0;
        assert!((shape.bbox.width - width).abs() < 1e-4, "{:?}", shape.bbox);
        assert!((shape.bbox.height - 87.0).abs() < 1e-4, "{:?}", shape.bbox);
    }

    // A hexagon with a height alone, as the default rendering gives a node for the edges of its
    // busiest side, is that tall and as wide as its label and the sides of that height need; its
    // label keeps its own wrap.
    #[test]
    fn a_hexagon_with_a_height_alone_takes_it_and_keeps_its_label() {
        let label = LabelLayout::of_box(BBox::new(-60.0, 0.0, 120.0, 17.0));
        let mut hexagon = node("hexagon", "neo");
        hexagon.height = Some(208.0);
        assert_eq!(hexagon_wrap_width(&hexagon), None);
        let shape = draw_box(&hexagon, &label);
        let m = 208.0 / 3.5;
        assert!((shape.bbox.height - 208.0).abs() < 1e-4, "{:?}", shape.bbox);
        let width = 120.0 + 2.0 * m + 32.0;
        assert!((shape.bbox.width - width).abs() < 1e-4, "{:?}", shape.bbox);
    }

    // A hexagon with a width alone is that wide and as tall as its label needs.
    #[test]
    fn a_hexagon_with_a_width_alone_takes_it_and_keeps_its_label() {
        let label = LabelLayout::of_box(BBox::new(-60.0, 0.0, 120.0, 17.0));
        let mut hexagon = node("hexagon", "classic");
        hexagon.width = Some(400.0);
        assert_eq!(hexagon_wrap_width(&hexagon), None);
        let shape = draw_box(&hexagon, &label);
        assert!((shape.bbox.width - 400.0).abs() < 1e-4, "{:?}", shape.bbox);
        assert!((shape.bbox.height - 32.0).abs() < 1e-4, "{:?}", shape.bbox);
    }

    // A hexagon with a width and a height is narrowed by both before its label wraps
    // (`hexagon.ts` 40-45).
    #[test]
    fn a_hexagon_with_a_width_and_a_height_narrows_its_label() {
        let mut hexagon = node("hexagon", "neo");
        (hexagon.width, hexagon.height) = (Some(300.0), Some(140.0));
        let m = 140.0 / 3.5;
        assert_eq!(hexagon_wrap_width(&hexagon), Some(300.0 - 2.0 * m - 32.0));
        let label = LabelLayout::of_box(BBox::new(-60.0, 0.0, 120.0, 17.0));
        let shape = draw_box(&hexagon, &label);
        assert!((shape.bbox.width - 300.0).abs() < 1e-4, "{:?}", shape.bbox);
        assert!((shape.bbox.height - 140.0).abs() < 1e-4, "{:?}", shape.bbox);
    }

    /// The decision for a label box.
    fn flat(label: BBox) -> crate::unified::shapes::ShapeOutput {
        use crate::unified::Fixture;
        use ferrigura_model::config::MermaidConfig;
        let fixture = Fixture::new(
            MermaidConfig::default(),
            &super::super::test_support::theme(),
        );
        let config = fixture.config();
        let mut node = node("question", "neo");
        node.label = "Valid?".to_owned();
        crate::unified::shapes::draw(&ShapeInput {
            node: &node,
            label: Some(&LabelLayout::of_box(label)),
            config: &config,
            dir: Some("TB"),
        })
        .expect("the shape is known")
    }

    /// The corners of the outline that the polygon of a shape's SVG draws.
    fn drawn_points(svg: &str) -> Vec<Point> {
        let marker = "points=\"";
        let rest = &svg[svg.find(marker).expect("a polygon") + marker.len()..];
        rest[..rest.find('"').expect("the points' end")]
            .split(' ')
            .map(|pair| {
                let (x, y) = pair.split_once(',').expect("a pair");
                Point::new(x.parse().unwrap(), y.parse().unwrap())
            })
            .collect()
    }

    // The sides of the slanted shapes lean by half of the height, and less in a box that is too
    // narrow for that. The shape keeps its height.
    #[test]
    fn a_slanted_side_leans_less_where_the_node_may_not_be_as_wide() {
        let label = LabelLayout::of_box(BBox::new(-30.0, 0.0, 60.0, 117.0));
        for shape in ["lean_right", "lean_left", "trapezoid", "inv_trapezoid"] {
            let mut node = node(shape, "neo");
            let own = draw_box(&node, &label).bbox;
            node.widest = Some(own.width + 1.0);
            assert_eq!(draw_box(&node, &label).bbox, own, "{shape}");
            node.widest = Some(own.width - 40.0);
            let narrow = draw_box(&node, &label).bbox;
            assert!((narrow.width - (own.width - 40.0)).abs() < 1e-4, "{shape}");
            assert_eq!(narrow.height, own.height, "{shape}");
        }
    }

    #[test]
    fn the_decision_is_a_flat_rhombus_that_holds_its_label() {
        for (width, height) in [(45.0, 17.0), (93.0, 17.0), (180.0, 34.0), (200.0, 51.0)] {
            let shape = flat(BBox::new(-width / 2.0, 0.0, width, height));
            let bbox = shape.bbox;
            assert!(bbox.width > bbox.height, "{bbox:?}");
            assert_eq!(bbox.height, 2.0 * height + FLAT_DIAMOND_PAD_Y);
            // The label's box fits: w / W + h / H stays below 1.
            assert!(width / bbox.width + height / bbox.height < 1.0, "{bbox:?}");
            // At least as wide as a box of the minimum width.
            assert!(bbox.width >= 120.0 + 2.0 * FLAT_DIAMOND_PAD_X);
            // The outline is the box's rhombus: its tips are the middles of the box's sides.
            // The SVG writes the points to float32 precision.
            let points = drawn_points(&shape.svg);
            let drawn = BBox::from_points(points.iter().copied()).expect("points");
            for (a, b) in [
                (drawn.x, bbox.x),
                (drawn.y, bbox.y),
                (drawn.width, bbox.width),
                (drawn.height, bbox.height),
            ] {
                assert!((a - b).abs() < 1e-4, "{drawn:?} {bbox:?}");
            }
            for (drawn, corner) in points
                .iter()
                .zip(flat_diamond_points(bbox.width, bbox.height))
            {
                assert!(drawn.distance(corner) < 1e-4, "{drawn:?} {corner:?}");
            }
        }
    }

    #[test]
    fn an_edge_is_clipped_on_the_outline_of_the_decision() {
        let shape = flat(BBox::new(-50.0, 0.0, 100.0, 17.0));
        let (width, height) = (shape.bbox.width, shape.bbox.height);
        let node = CenterBox::new(300.0, 200.0, width, height);
        let on_outline = |point: Point| {
            ((point.x - 300.0).abs() / (width / 2.0) + (point.y - 200.0).abs() / (height / 2.0)
                - 1.0)
                .abs()
                < 1e-9
        };
        for probe in [
            Point::new(300.0, 500.0),
            Point::new(310.0, 500.0),
            Point::new(0.0, 200.0),
            Point::new(700.0, 150.0),
            Point::new(260.0, -40.0),
        ] {
            let point = shape.intersect.intersect(node, probe);
            assert!(on_outline(point), "{probe:?} -> {point:?}");
        }
        // Straight down and straight across meet the tips.
        for (probe, tip) in [
            (
                Point::new(300.0, 500.0),
                Point::new(300.0, 200.0 + height / 2.0),
            ),
            (
                Point::new(900.0, 200.0),
                Point::new(300.0 + width / 2.0, 200.0),
            ),
        ] {
            let point = shape.intersect.intersect(node, probe);
            assert!(point.distance(tip) < 1e-9, "{point:?}");
        }
    }

    #[test]
    fn a_subroutine_frame_is_eight_wide_on_each_side() {
        let label = LabelLayout::of_box(BBox::new(-60.0, 0.0, 120.0, 17.0));
        let shape = draw_box(&node("subroutine", "neo"), &label);
        // width 120 + 16 + 28 = 164; height 17 + 12 = 29.
        assert!((shape.bbox.width - 164.0).abs() < 1e-9, "{:?}", shape.bbox);
        assert!((shape.bbox.height - 29.0).abs() < 1e-9, "{:?}", shape.bbox);
    }
}
