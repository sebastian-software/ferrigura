//! The nine BPMN shapes: the start, intermediate, boundary and end events, the gateway, the
//! activity, the data object, the data store and the text annotation. Ports of the `bpmn*.ts`
//! handlers of Mermaid 12.4.1 (`shapes/bpmnShapeCore.ts` and the files beside it); Mermaid 13
//! accepts the names and draws a rectangle. See `docs/diagrams/flowchart.md#shapes`.
//!
//! An event, a gateway and the two data shapes have a fixed size, and the label stands below the
//! drawing as a caption. The node's box keeps the same room above the drawing, so that the drawing
//! stays at the node's center.

use super::util::{Part, attribute, centered_label_offset, label_helper, styles2string};
use super::{Intersect, ShapeInput};
use crate::svg::number;
use crate::unified::geom::{BBox, Point};
use crate::unified::label::LabelLayout;

/// The diameter of an event.
const EVENT_DIAMETER: f64 = 36.0;
/// The gap between the two rings of an intermediate or a boundary event.
const RING_GAP: f64 = 3.0;
/// The width and the height of a gateway.
const GATEWAY_SIZE: f64 = 50.0;
/// The least size of an activity.
const ACTIVITY_SIZE: (f64, f64) = (100.0, 80.0);
/// The room around an activity's label: both sides together.
const ACTIVITY_PADDING: (f64, f64) = (16.0, 20.0);
/// The corner radius of an activity.
const ACTIVITY_RADIUS: f64 = 10.0;
/// The size of a data object, and of its folded corner.
const DATA_SIZE: (f64, f64) = (36.0, 50.0);
const DATA_FOLD: f64 = 10.0;
/// The width and the height of a data store, and the vertical radius of its caps.
const STORE_SIZE: f64 = 50.0;
const STORE_CAP: f64 = 6.0;
/// The space between a drawing and its caption.
const LABEL_GAP: f64 = 6.0;
/// The padding of an annotation, the length of its bracket's arms and its least height.
const ANNOTATION_PADDING: f64 = 8.0;
const ANNOTATION_ARM: f64 = 6.0;
const ANNOTATION_HEIGHT: f64 = 28.0;
/// The width an annotation's label wraps at (`node.wrappingWidth` in `bpmnAnnotation.ts`).
pub(super) const ANNOTATION_WRAP: f64 = 160.0;

/// The start event: one ring.
pub(super) fn start(input: &ShapeInput<'_>) -> Part {
    event(input, "start", 1, 1.6)
}

/// The intermediate event: two rings.
pub(super) fn intermediate(input: &ShapeInput<'_>) -> Part {
    event(input, "intermediate", 2, 1.4)
}

/// The boundary event: two rings, as the intermediate event has.
pub(super) fn boundary(input: &ShapeInput<'_>) -> Part {
    event(input, "boundary", 2, 1.4)
}

/// The end event: one heavy ring.
pub(super) fn end(input: &ShapeInput<'_>) -> Part {
    event(input, "end", 1, 3.4)
}

/// `bpmnEvent.ts`: the rings of an event. Their weight is inline, as in the reference, because it
/// tells the events apart; the node's own declarations are `!important` and win over it.
fn event(input: &ShapeInput<'_>, position: &str, rings: u8, stroke_width: f64) -> Part {
    let styles = styles2string(input.node);
    let radius = EVENT_DIAMETER / 2.0;
    let mut svg = String::from("<g class=\"bpmn-event-body\">");
    for ring in 0..rings {
        // The shadow is the outer ring's.
        let (class, filter) = if ring == 0 {
            ("bpmn-event-ring", "")
        } else {
            ("bpmn-event-ring bpmn-event-ring-inner", ";filter:none")
        };
        let mut style = format!("stroke-width:{}px{filter}", number(stroke_width));
        if !styles.node.is_empty() {
            style.push(';');
            style.push_str(&styles.node);
        }
        svg.push_str(&format!(
            "<circle class=\"{class} bpmn-event-{position}\"{} r=\"{}\" cx=\"0\" cy=\"0\"/>",
            attribute("style", &style),
            number(radius - f64::from(ring) * RING_GAP),
        ));
    }
    svg.push_str("</g>");
    captioned(
        input,
        svg,
        (EVENT_DIAMETER, EVENT_DIAMETER),
        Intersect::Circle { radius },
    )
}

/// `bpmnGateway.ts`: a diamond of a fixed size.
pub(super) fn gateway(input: &ShapeInput<'_>) -> Part {
    let styles = styles2string(input.node);
    let half = GATEWAY_SIZE / 2.0;
    let h = number(half);
    let svg = format!(
        "<polygon class=\"bpmn-gateway-diamond\"{} points=\"0,-{h} {h},0 0,{h} -{h},0\"/>",
        attribute("style", &styles.node),
    );
    let outline = Intersect::Polygon {
        points: vec![
            Point::new(0.0, -half),
            Point::new(half, 0.0),
            Point::new(0.0, half),
            Point::new(-half, 0.0),
        ],
    };
    captioned(input, svg, (GATEWAY_SIZE, GATEWAY_SIZE), outline)
}

/// `bpmnActivity.ts`: a rounded box around the label, at least 100 by 80. It takes a size the
/// layout gives it, as the rectangles do.
pub(super) fn activity(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let styles = styles2string(node);
    let label = label_helper(input, true);
    let (floor_width, floor_height) = node.size_floor.unwrap_or_default();
    let width = (label.bbox.width + ACTIVITY_PADDING.0)
        .max(ACTIVITY_SIZE.0)
        .max(node.width.unwrap_or(0.0))
        .max(floor_width);
    let height = (label.bbox.height + ACTIVITY_PADDING.1)
        .max(ACTIVITY_SIZE.1)
        .max(node.height.unwrap_or(0.0))
        .max(floor_height);
    let bbox = BBox::new(-width / 2.0, -height / 2.0, width, height);
    let radius = number(ACTIVITY_RADIUS);
    let svg = format!(
        "<rect class=\"bpmn-activity-rect label-container\"{} rx=\"{radius}\" ry=\"{radius}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
        attribute("style", &styles.node),
        number(bbox.x),
        number(bbox.y),
        number(width),
        number(height),
    );
    Part::with_centered_label(svg, bbox, Intersect::Rect, label)
}

/// `bpmnDataObject.ts`: a page with a folded corner.
pub(super) fn data_object(input: &ShapeInput<'_>) -> Part {
    let styles = styles2string(input.node);
    let (right, bottom) = (DATA_SIZE.0 / 2.0, DATA_SIZE.1 / 2.0);
    let (r, b) = (number(right), number(bottom));
    let (fold_x, fold_y) = (number(right - DATA_FOLD), number(DATA_FOLD - bottom));
    let svg = format!(
        "<path class=\"bpmn-data-page outer-path\"{} d=\"M-{r},-{b}H{fold_x}L{r},{fold_y}V{b}H-{r}Z\"/><path class=\"bpmn-data-fold\"{} d=\"M{fold_x},-{b}V{fold_y}H{r}\"/>",
        attribute("style", &styles.node),
        attribute("style", &unfilled(&styles.node)),
    );
    let outline = Intersect::Polygon {
        points: vec![
            Point::new(-right, -bottom),
            Point::new(right - DATA_FOLD, -bottom),
            Point::new(right, DATA_FOLD - bottom),
            Point::new(right, bottom),
            Point::new(-right, bottom),
        ],
    };
    captioned(input, svg, DATA_SIZE, outline)
}

/// `bpmnDataStore.ts`: a drum with three rings at its top.
pub(super) fn data_store(input: &ShapeInput<'_>) -> Part {
    let styles = styles2string(input.node);
    let half = STORE_SIZE / 2.0;
    let cap = half - STORE_CAP;
    let (h, c, s) = (number(half), number(cap), number(STORE_SIZE));
    let ry = number(STORE_CAP);
    let mut svg = format!(
        "<path class=\"bpmn-store-body outer-path\"{} d=\"M-{h},-{c}a{h},{ry} 0 0 1 {s},0V{c}a{h},{ry} 0 0 1 -{s},0Z\"/>",
        attribute("style", &styles.node),
    );
    let ring_style = attribute("style", &unfilled(&styles.node));
    for offset in [0.0, 5.0, 10.0] {
        svg.push_str(&format!(
            "<path class=\"bpmn-store-rings\"{ring_style} d=\"M-{h},{}a{h},{ry} 0 0 0 {s},0\"/>",
            number(offset - cap),
        ));
    }
    // The caps as chords, from the left end of the upper one around the drum. The intersect of the
    // cylinder shape (`Intersect::Cylinder`) is off by some units beside the caps of a drum as
    // small as this one.
    const CHORDS: u8 = 16;
    let arc = |center: f64, from: f64| {
        (0..=CHORDS).map(move |step| {
            let angle = from + std::f64::consts::PI * f64::from(step) / f64::from(CHORDS);
            let (sin, cos) = ferrigura_jsmath::sin_cos(angle);
            Point::new(half * cos, center + STORE_CAP * sin)
        })
    };
    let outline = Intersect::Polygon {
        points: arc(-cap, std::f64::consts::PI)
            .chain(arc(cap, 0.0))
            .collect(),
    };
    captioned(input, svg, (STORE_SIZE, STORE_SIZE), outline)
}

/// `bpmnAnnotation.ts`: a bracket at the left of the text. It has no outline of its own, so edges
/// meet its box.
pub(super) fn annotation(input: &ShapeInput<'_>) -> Part {
    let node = input.node;
    let styles = styles2string(node);
    let label = label_helper(input, true);
    let width = (label.bbox.width + 2.0 * ANNOTATION_PADDING + ANNOTATION_ARM)
        .max(node.width.unwrap_or(0.0));
    let height = (label.bbox.height + 2.0 * ANNOTATION_PADDING)
        .max(ANNOTATION_HEIGHT)
        .max(node.height.unwrap_or(0.0));
    let bbox = BBox::new(-width / 2.0, -height / 2.0, width, height);
    let svg = format!(
        "<path class=\"bpmn-annotation-bracket\"{} d=\"M{},{}h-{arm}V{}h{arm}\"/>",
        attribute("style", &unfilled(&styles.node)),
        number(bbox.x + ANNOTATION_ARM),
        number(bbox.y),
        number(bbox.bottom()),
        arm = number(ANNOTATION_ARM),
    );
    let mut part = Part::with_centered_label(svg, bbox, Intersect::Rect, label);
    // The text is centered in the room to the right of the bracket.
    part.label_offset = part
        .label_offset
        .map(|offset| Point::new(offset.x + ANNOTATION_ARM / 2.0, offset.y));
    part
}

/// The style of a line that no fill belongs to: the node's declarations, without a fill.
fn unfilled(style: &str) -> String {
    if style.is_empty() {
        return "fill:none".to_owned();
    }
    let mut out: Vec<&str> = style
        .split(';')
        .filter(|declaration| !declaration.starts_with("fill:"))
        .collect();
    out.push("fill:none !important");
    out.join(";")
}

/// A drawing of the given size with its label below it. The box keeps the caption's room above the
/// drawing too.
fn captioned(
    input: &ShapeInput<'_>,
    svg: String,
    (width, height): (f64, f64),
    outline: Intersect,
) -> Part {
    let label = label_helper(input, true);
    if input.node.label.is_empty() || label.bbox.height <= 0.0 {
        let bbox = BBox::new(-width / 2.0, -height / 2.0, width, height);
        return Part::without_label(svg, bbox, outline);
    }
    let band = LABEL_GAP + label.bbox.height;
    let whole = (width.max(label.bbox.width), height + 2.0 * band);
    let intersect = Intersect::Captioned {
        outline: Box::new(outline),
        size: (width, height),
        caption: BBox::new(
            -label.bbox.width / 2.0,
            height / 2.0 + LABEL_GAP,
            label.bbox.width,
            label.bbox.height,
        ),
    };
    Part {
        svg,
        after_label: String::new(),
        bbox: BBox::new(-whole.0 / 2.0, -whole.1 / 2.0, whole.0, whole.1),
        intersect,
        label_offset: Some(caption_offset(&label, height / 2.0 + LABEL_GAP)),
        label: Some(label),
    }
}

/// The offset of a caption whose text box starts at `top`.
fn caption_offset(label: &LabelLayout, top: f64) -> Point {
    Point::new(centered_label_offset(label).x, top - label.bbox.y)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{draw_box, node};
    use super::*;
    use crate::unified::geom::CenterBox;
    use crate::unified::shapes::ShapeOutput;

    /// The shape around a label of the given size, for a node that names it.
    fn labeled(shape: &str, width: f64, height: f64) -> ShapeOutput {
        let mut node = node(shape, "neo");
        node.label = "Step".to_owned();
        draw_box(
            &node,
            &LabelLayout::of_box(BBox::new(-width / 2.0, 3.0, width, height)),
        )
    }

    // bpmnShapeRendering.spec.ts, "BPMN event rendering".

    #[test]
    fn draws_the_rings_of_each_event() {
        for (shape, rings) in [
            ("bpmn-start", 1),
            ("bpmn-end", 1),
            ("bpmn-intermediate", 2),
            ("bpmn-boundary", 2),
        ] {
            let svg = labeled(shape, 40.0, 17.0).svg;
            assert_eq!(svg.matches("<circle ").count(), rings, "{shape}: {svg}");
        }
    }

    #[test]
    fn gives_the_end_event_a_heavier_ring_than_the_start_event() {
        assert!(
            labeled("bpmn-start", 40.0, 17.0)
                .svg
                .contains("style=\"stroke-width:1.6px\"")
        );
        assert!(
            labeled("bpmn-end", 40.0, 17.0)
                .svg
                .contains("style=\"stroke-width:3.4px\"")
        );
    }

    // "BPMN geometry is fixed, not label-driven".

    #[test]
    fn keeps_the_drawing_at_its_size_however_long_the_caption_is() {
        let short = labeled("bpmn-start", 20.0, 17.0);
        let long = labeled("bpmn-start", 300.0, 17.0);
        assert_eq!(short.svg, long.svg);
        // The box holds the caption, with the same room above the ring.
        assert_eq!(short.bbox, BBox::new(-18.0, -41.0, 36.0, 82.0));
        assert_eq!(long.bbox, BBox::new(-150.0, -41.0, 300.0, 82.0));
        // The text's own box starts 3 below the label's origin, and 6 below the ring.
        assert_eq!(long.label_offset, Some(Point::new(0.0, 21.0)));
    }

    #[test]
    fn docks_an_edge_on_the_drawing_and_not_on_the_box_of_the_caption() {
        let at = |shape: &ShapeOutput, x: f64, y: f64| {
            let bbox = shape.bbox;
            shape.intersect.intersect(
                CenterBox::new(0.0, 0.0, bbox.width, bbox.height),
                Point::new(x, y),
            )
        };
        let start = labeled("bpmn-start", 300.0, 17.0);
        assert_eq!(at(&start, 1000.0, 0.0), Point::new(18.0, 0.0));
        // From below, the edge ends at the caption and not on the ring behind it.
        assert_eq!(at(&start, 0.0, 1000.0), Point::new(0.0, 41.0));
        let gateway = labeled("bpmn-gateway", 300.0, 17.0);
        assert_eq!(at(&gateway, 1000.0, 0.0), Point::new(25.0, 0.0));
        let data = labeled("bpmn-data", 300.0, 17.0);
        assert_eq!(at(&data, -1000.0, 0.0), Point::new(-18.0, 0.0));
        assert_eq!(at(&data, 0.0, -1000.0), Point::new(0.0, -25.0));
        // Towards the folded corner, the edge ends on the fold and not in the corner cut off.
        let corner = at(&data, 700.0, -1000.0);
        assert!((corner.x - corner.y - 33.0).abs() < 1e-9, "{corner:?}");
        // The drum's side ends 6 before its top, where the cap starts.
        let store = labeled("bpmn-data-store", 300.0, 17.0);
        for (towards, end) in [
            ((0.0, -1000.0), (0.0, -25.0)),
            ((-1000.0, 0.0), (-25.0, 0.0)),
            ((2500.0, -1900.0), (25.0, -19.0)),
        ] {
            let met = at(&store, towards.0, towards.1);
            assert!(met.distance(Point::new(end.0, end.1)) < 1e-9, "{met:?}");
        }
    }

    #[test]
    fn a_drawing_without_a_label_is_its_own_box() {
        for (shape, width, height) in [
            ("bpmn-end", 36.0, 36.0),
            ("bpmn-gateway", 50.0, 50.0),
            ("bpmn-data", 36.0, 50.0),
            ("bpmn-data-store", 50.0, 50.0),
        ] {
            let drawn = draw_box(&node(shape, "neo"), &LabelLayout::of_box(BBox::default()));
            assert_eq!(drawn.label, None, "{shape}");
            assert_eq!(
                drawn.bbox,
                BBox::new(-width / 2.0, -height / 2.0, width, height),
                "{shape}"
            );
        }
    }

    // "BPMN shapes draw their own marks".

    #[test]
    fn draws_each_shape_by_its_own_marks() {
        for (shape, class) in [
            ("bpmn-gateway", "bpmn-gateway-diamond"),
            ("bpmn-activity", "bpmn-activity-rect"),
            ("bpmn-data", "bpmn-data-page"),
            ("bpmn-data-store", "bpmn-store-body"),
            ("bpmn-annotation", "bpmn-annotation-bracket"),
        ] {
            let svg = labeled(shape, 40.0, 17.0).svg;
            assert!(svg.contains(class), "{shape}: {svg}");
        }
    }

    #[test]
    fn an_activity_is_at_least_100_by_80_and_takes_a_larger_size_it_is_given() {
        assert_eq!(
            labeled("bpmn-activity", 40.0, 17.0).bbox,
            BBox::new(-50.0, -40.0, 100.0, 80.0)
        );
        assert_eq!(
            labeled("bpmn-activity", 120.0, 100.0).bbox,
            BBox::new(-68.0, -60.0, 136.0, 120.0)
        );
        let mut wide = node("bpmn-activity", "neo");
        wide.width = Some(180.0);
        let drawn = draw_box(&wide, &LabelLayout::of_box(BBox::default()));
        assert_eq!(drawn.bbox, BBox::new(-90.0, -40.0, 180.0, 80.0));
    }

    #[test]
    fn the_nodes_declarations_win_over_a_rings_weight_and_do_not_fill_a_line() {
        let mut end = node("bpmn-end", "neo");
        end.css_styles = vec!["stroke-width:1px".to_owned(), "fill:red".to_owned()];
        let drawn = draw_box(&end, &LabelLayout::of_box(BBox::default()));
        assert!(
            drawn.svg.contains(
                "style=\"stroke-width:3.4px;stroke-width:1px !important;fill:red !important\""
            ),
            "{}",
            drawn.svg
        );
        let mut note = node("bpmn-annotation", "neo");
        note.css_styles = vec!["stroke:blue".to_owned(), "fill:red".to_owned()];
        let drawn = draw_box(&note, &LabelLayout::of_box(BBox::default()));
        assert!(
            drawn
                .svg
                .contains("style=\"stroke:blue !important;fill:none !important\""),
            "{}",
            drawn.svg
        );
    }
}
