//! The markers of a cut edge (`crate::flowchart::connectors`): a small tag with the connector's
//! letter that points along the flow. The exit marker, where the edge leaves its source, is filled;
//! the entry marker, where it reaches its target, is an outline. Its `<title>` names the node at the
//! other end. An exit marker read by name carries the airport's name and runs as long as the name;
//! the airport then carries a badge, a filled tag with an arrow that points into it.

use super::util::{Part, centered_label_offset, label_helper, points_attribute};
use super::{Intersect, ShapeInput};
use crate::svg::escape;
use crate::unified::geom::{BBox, Point};

/// The room between the letter and the sides of the tag.
const PAD: f64 = 7.0;
/// How far the point of the tag reaches beyond its body.
const POINT: f64 = 7.0;
/// The least size of the tag's body across the flow.
const MIN_ACROSS: f64 = 24.0;

/// Draws an exit marker (`filled`) or an entry marker.
pub(super) fn connector(input: &ShapeInput<'_>, filled: bool) -> Part {
    let label = label_helper(input, true);
    let dir = input.dir.unwrap_or("TB");
    // A name stays one line: a tag that points sideways runs as long as its name.
    let named = input.node.css_classes.contains("connector-name");
    let (across, along) = if named && matches!(dir, "LR" | "RL") {
        (
            (label.bbox.height + PAD).max(MIN_ACROSS),
            label.bbox.width + 2.0 * PAD,
        )
    } else {
        (
            (label.bbox.width + 2.0 * PAD).max(MIN_ACROSS),
            label.bbox.height + PAD,
        )
    };
    let points = outline(dir, across, along);
    let class = if filled {
        "connector-exit"
    } else {
        "connector-entry"
    };
    let title = title(input);
    let svg = format!(
        "{title}<polygon class=\"label-container {class}\" points=\"{}\"/>",
        points_attribute(&points)
    );
    let bbox = BBox::from_points(points.iter().copied()).unwrap_or_default();
    // The letter stands at the center of the body, half the point back from the node's center.
    let centered = centered_label_offset(&label);
    let back = turn(dir, 0.0, -POINT / 2.0);
    Part {
        svg,
        after_label: String::new(),
        bbox,
        intersect: Intersect::Polygon { points },
        label_offset: Some(Point::new(centered.x + back.x, centered.y + back.y)),
        label: Some(label),
    }
}

/// The marker's `<title>`, from its tooltip.
fn title(input: &ShapeInput<'_>) -> String {
    input
        .node
        .tooltip
        .as_deref()
        .map_or_else(String::new, |title| {
            format!("<title>{}</title>", escape(title))
        })
}

/// A point given in the frame of a flow from top to bottom (`x` across, `y` along), in the frame of
/// the flow `dir`.
fn turn(dir: &str, x: f64, y: f64) -> Point {
    match dir {
        "BT" => Point::new(x, -y),
        "LR" => Point::new(y, x),
        "RL" => Point::new(-y, x),
        _ => Point::new(x, y),
    }
}

/// The tag's outline around the node's center: a body `across` wide and `along` long, with a point
/// that adds [`POINT`] in the direction of the flow. The label stays at the center of the body,
/// so the body is moved back by half the point.
fn outline(dir: &str, across: f64, along: f64) -> Vec<Point> {
    let (a, b) = (across / 2.0, along / 2.0);
    let back = -b - POINT / 2.0;
    let front = b - POINT / 2.0;
    let tip = b + POINT / 2.0;
    // In the frame of a flow from top to bottom: x across, y along.
    let tag = [(-a, back), (a, back), (a, front), (0.0, tip), (-a, front)];
    tag.iter().map(|&(x, y)| turn(dir, x, y)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tag_points_along_the_flow() {
        // The fourth point is the tip, 10 down the body and half the point beyond it.
        let tip = |dir| outline(dir, 24.0, 20.0)[3];
        assert_eq!(tip("TB"), Point::new(0.0, 13.5));
        assert_eq!(tip("BT"), Point::new(0.0, -13.5));
        assert_eq!(tip("LR"), Point::new(13.5, 0.0));
        assert_eq!(tip("RL"), Point::new(-13.5, 0.0));
        // The outline is as long behind the center as before it.
        let ys: Vec<f64> = outline("TB", 24.0, 20.0).iter().map(|p| p.y).collect();
        assert_eq!(ys.iter().copied().fold(f64::INFINITY, f64::min), -13.5);
    }
}
