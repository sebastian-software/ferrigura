//! The round shapes: `circle` and `doublecircle`, ports of `shapes/circle.ts` and
//! `shapes/doubleCircle.ts`, and the ellipse of Mermaid 13. The circles size themselves from the label's diagonal, not from the minimum node width
//! (`ignoreMinWidth`). See `docs/diagrams/flowchart.md#shapes`.

use ferrigura_jsmath::pow;

use super::util::{Part, attribute, label_helper, styles2string};
use super::{Intersect, ShapeInput};
use crate::svg::number;
use crate::unified::geom::BBox;

/// `circle.ts`: a circle around the label. Its radius is half the label's diagonal plus 16 in the
/// neo look, and plus half the padding in the classic look.
pub(super) fn circle(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let styles = styles2string(node);
    let label = label_helper(input, true);
    let label_radius = (pow(label.bbox.width, 2.0) + pow(label.bbox.height, 2.0)).sqrt() / 2.0;
    let radius = if node.is_neo() {
        label_radius + 16.0
    } else {
        label_radius + node.padding / 2.0
    };
    let svg = format!(
        "<circle class=\"basic label-container\"{} r=\"{}\" cx=\"0\" cy=\"0\"/>",
        attribute("style", &styles.node),
        number(radius),
    );
    let bbox = BBox::new(-radius, -radius, 2.0 * radius, 2.0 * radius);
    Part::with_centered_label(svg, bbox, Intersect::Circle { radius }, label)
}

/// The ellipse that `(-text-)` draws, as Mermaid 13 sizes it (`shared/shapes/extended.ts`): the
/// label's width times 1.3 and its height times 1.2, each plus twice the rectangle's padding (16 and
/// 12 in the neo look, twice the padding and the padding in the classic look). The minimum node
/// width does not apply. It is a path, so the neo look's outline and shadow reach it.
pub(super) fn ellipse(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let styles = styles2string(node);
    let (pad_x, pad_y) = if node.is_neo() {
        (16.0, 12.0)
    } else {
        (2.0 * node.padding, node.padding)
    };
    let label = label_helper(input, true);
    let rx = (label.bbox.width * 1.3 + 2.0 * pad_x) / 2.0;
    let ry = (label.bbox.height * 1.2 + 2.0 * pad_y) / 2.0;
    let (x, y) = (number(rx), number(ry));
    let svg = format!(
        "<path class=\"basic label-container outer-path\"{} d=\"M-{x},0A{x},{y} 0 1,0 {x},0A{x},{y} 0 1,0 -{x},0Z\"/>",
        attribute("style", &styles.node),
    );
    let bbox = BBox::new(-rx, -ry, 2.0 * rx, 2.0 * ry);
    Part::with_centered_label(svg, bbox, Intersect::Ellipse { rx, ry }, label)
}

/// `mindmapCircle.ts`: the circle handler of `circle.ts` with the options `{ padding: node.padding }`.
/// Its radius is half the label's diagonal plus the node's whole padding in the classic look, and
/// plus 16 in the neo look (`circle.ts` 23-29; the neo branch ignores the padding). The label's
/// minimum width does not apply (`ignoreMinWidth`).
pub(super) fn mindmap_circle(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let styles = styles2string(node);
    let label = label_helper(input, true);
    let label_radius = (pow(label.bbox.width, 2.0) + pow(label.bbox.height, 2.0)).sqrt() / 2.0;
    let radius = if node.is_neo() {
        label_radius + 16.0
    } else {
        label_radius + node.padding
    };
    let svg = format!(
        "<circle class=\"basic label-container\"{} r=\"{}\" cx=\"0\" cy=\"0\"/>",
        attribute("style", &styles.node),
        number(radius),
    );
    let bbox = BBox::new(-radius, -radius, 2.0 * radius, 2.0 * radius);
    Part::with_centered_label(svg, bbox, Intersect::Circle { radius }, label)
}

/// `doubleCircle.ts`: two concentric circles around the label. The inner ring is the label's
/// diagonal plus 16 in neo and plus the padding in classic; the outer ring is 12 (neo) or 5
/// (classic) further out.
pub(super) fn double_circle(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let styles = styles2string(node);
    let (gap, label_padding) = if node.is_neo() {
        (12.0, 16.0)
    } else {
        (5.0, node.padding)
    };
    let label = label_helper(input, true);
    let label_radius = (pow(label.bbox.width, 2.0) + pow(label.bbox.height, 2.0)).sqrt() / 2.0;
    // A node with a width (a block in its placed pass) takes its inner ring from that width, as
    // `doubleCircle.ts` 26 reads `node.width`.
    let inner_radius = match node.width.filter(|width| *width != 0.0) {
        Some(width) => width / 2.0,
        None => label_radius,
    } + label_padding;
    let outer_radius = inner_radius + gap;
    let style = attribute("style", &styles.node);
    let svg = format!(
        "<g class=\"basic label-container\"{style}><circle class=\"outer-circle\"{style} r=\"{}\" cx=\"0\" cy=\"0\"/><circle class=\"inner-circle\"{style} r=\"{}\" cx=\"0\" cy=\"0\"/></g>",
        number(outer_radius),
        number(inner_radius),
    );
    let bbox = BBox::new(
        -outer_radius,
        -outer_radius,
        2.0 * outer_radius,
        2.0 * outer_radius,
    );
    Part::with_centered_label(
        svg,
        bbox,
        Intersect::Circle {
            radius: outer_radius,
        },
        label,
    )
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{draw_box, node};
    use super::*;
    use crate::unified::label::LabelLayout;
    use crate::unified::shapes::ShapeOutput;

    /// The radius of the circle or the ring with the given class in the markup.
    fn radius_of(svg: &str, class: &str) -> f64 {
        let marker = format!("class=\"{class}\"");
        let start = svg
            .find(&marker)
            .unwrap_or_else(|| panic!("no {class} in {svg}"));
        let rest = &svg[start..];
        let r = rest.find("r=\"").expect("a radius") + 3;
        let end = rest[r..].find('"').expect("the end of the radius");
        rest[r..r + end].parse().expect("a number")
    }

    fn labeled(shape: &str, look: &str, width: f64, height: f64) -> ShapeOutput {
        let mut node = node(shape, look);
        node.padding = 16.0;
        node.label = "a".to_owned();
        draw_box(
            &node,
            &LabelLayout::of_box(BBox::new(-width / 2.0, 0.0, width, height)),
        )
    }

    // util.spec.ts, "circle shapes and minNodeWidth": the label box is empty here, so only the
    // padding and the floor of the minimum width could size the circle.

    #[test]
    fn an_ellipse_is_the_label_scaled_by_1_3_and_1_2_plus_the_rectangle_padding() {
        let shape = labeled("ellipse", "neo", 100.0, 20.0);
        // 100 * 1.3 + 2 * 16 by 20 * 1.2 + 2 * 12.
        assert_eq!(shape.bbox, BBox::new(-81.0, -24.0, 162.0, 48.0));
        assert_eq!(shape.intersect, Intersect::Ellipse { rx: 81.0, ry: 24.0 });
        assert!(
            shape
                .svg
                .contains("d=\"M-81,0A81,24 0 1,0 81,0A81,24 0 1,0 -81,0Z\""),
            "{}",
            shape.svg
        );
        let classic = labeled("ellipse", "classic", 100.0, 20.0);
        // The classic look pads by twice the padding (16) and the padding.
        assert_eq!(classic.bbox, BBox::new(-97.0, -28.0, 194.0, 56.0));
    }

    #[test]
    fn sizes_a_circle_from_its_label_not_the_minimum_node_width() {
        let shape = labeled("circle", "classic", 0.0, 0.0);
        assert!(
            (radius_of(&shape.svg, "basic label-container") - 8.0).abs() < 1e-9,
            "{}",
            shape.svg
        );
    }

    #[test]
    fn pads_a_neo_circle_like_the_inner_ring_of_a_neo_double_circle() {
        let shape = labeled("circle", "neo", 0.0, 0.0);
        assert!(
            (radius_of(&shape.svg, "basic label-container") - 16.0).abs() < 1e-9,
            "{}",
            shape.svg
        );
    }

    #[test]
    fn sizes_a_double_circle_from_its_label_not_the_minimum_node_width() {
        let shape = labeled("doublecircle", "classic", 0.0, 0.0);
        assert!(
            (radius_of(&shape.svg, "inner-circle") - 16.0).abs() < 1e-9,
            "{}",
            shape.svg
        );
        assert!(
            (radius_of(&shape.svg, "outer-circle") - 21.0).abs() < 1e-9,
            "{}",
            shape.svg
        );
    }

    // labelContainment.spec.ts, "label containment": the circles fit the label's corners.

    const LABEL_BOXES: [(f64, f64); 3] = [(200.0, 24.0), (120.0, 110.0), (120.0, 240.0)];

    #[test]
    fn fits_inside_the_circle() {
        for look in ["neo", "classic"] {
            for (width, height) in LABEL_BOXES {
                let shape = labeled("circle", look, width, height);
                let r = radius_of(&shape.svg, "basic label-container");
                assert!(
                    r >= (width * width + height * height).sqrt() / 2.0,
                    "{look} {width}x{height}"
                );
            }
        }
    }

    #[test]
    fn fits_inside_the_double_circle() {
        for look in ["neo", "classic"] {
            for (width, height) in LABEL_BOXES {
                let shape = labeled("doublecircle", look, width, height);
                let inner = radius_of(&shape.svg, "inner-circle");
                assert!(
                    inner >= (width * width + height * height).sqrt() / 2.0,
                    "{look} {width}x{height}"
                );
            }
        }
    }
}
