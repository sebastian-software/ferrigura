//! Measured flowchart interchange for TALA and its development harness.

use std::collections::HashMap;
use std::time::Instant;

use ferrigura_model::flowchart::FlowchartDiagram;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::RenderError;
use crate::animation::Animation;
use crate::context::Context;
use crate::unified::geom::{BBox, Point};
use crate::unified::label::LabelLayout;
use crate::unified::pipeline::{self, Measured};
use crate::unified::shapes::{self, Intersect, ShapeInput, ShapeOutput, TalaPorts};
use crate::unified::{Config, Section};

type Flowchart<'a, 'b> = Context<'a, FlowchartDiagram, Section<'b>>;

/// Exports the sizes, directions and topology the two engines receive.
///
/// # Errors
/// Returns the flowchart's normal measurement errors.
pub fn measured_graph(input: &Flowchart<'_, '_>) -> Result<Value, RenderError> {
    let data = super::measure(input, false)?.data;
    let nodes = data.nodes.iter().map(|node| {
        let (label_width, label_height) = node.label_bbox.unwrap_or_default();
        json!({
            "id": node.id,
            "parentId": node.parent_id,
            "direction": tala_direction(&data, node),
            "isGroup": node.is_group,
            "shape": node.shape,
            "width": node.width.unwrap_or_default(),
            "height": node.height.unwrap_or_default(),
            "label": node.label,
            "labelWidth": label_width,
            "labelHeight": label_height,
        })
    });
    let edges = data.edges.iter().map(|edge| {
        json!({
            "id": edge.id,
            "source": edge.start,
            "target": edge.end,
            "sourceArrow": !matches!(edge.arrow_type_start.as_str(), "" | "none"),
            "targetArrow": !matches!(edge.arrow_type_end.as_str(), "" | "none"),
            "label": edge.label,
            "labelWidth": edge.width.unwrap_or_default(),
            "labelHeight": edge.height.unwrap_or_default(),
        })
    });
    Ok(json!({
        "direction": data.direction,
        "nodes": nodes.collect::<Vec<_>>(),
        "edges": edges.collect::<Vec<_>>(),
    }))
}

/// Exports geometry after Ferrigura's normal ELK layout and post-processing.
///
/// # Errors
/// Returns the flowchart's normal measurement or layout errors.
pub fn elk_geometry(input: &Flowchart<'_, '_>) -> Result<Value, RenderError> {
    let mut measured = super::measure(input, true)?;
    pipeline::lay_out_for_render(&mut measured, &Config::of(input))?;
    Ok(export_geometry(&measured))
}

/// Exports the presentation geometry used to paint a captured TALA layout.
///
/// # Errors
/// Returns an error if measurement fails or the capture does not cover the graph.
pub fn captured_geometry(input: &Flowchart<'_, '_>, capture: Value) -> Result<Value, RenderError> {
    let capture = serde_json::from_value(capture)
        .map_err(|error| RenderError::Layout(format!("invalid pilot geometry: {error}")))?;
    let mut measured = super::measure(input, false)?;
    apply(&mut measured, capture, &Config::of(input), true)?;
    Ok(export_geometry(&measured))
}

fn export_geometry(measured: &Measured) -> Value {
    let nodes = measured.data.nodes.iter().map(|node| {
        let width = node.width.unwrap_or_default();
        let height = node.height.unwrap_or_default();
        json!({
            "id": node.id,
            "x": node.x.map(|x| x - width / 2.0),
            "y": node.y.map(|y| y - height / 2.0),
            "width": width,
            "height": height,
        })
    });
    let edges = measured.data.edges.iter().map(|edge| {
        let points = edge
            .points
            .iter()
            .map(|point| json!({"x": point.x, "y": point.y}));
        let label = edge.x.zip(edge.y).map(|(x, y)| json!({"x": x, "y": y}));
        json!({"id": edge.id, "points": points.collect::<Vec<_>>(), "label": label})
    });
    json!({"nodes": nodes.collect::<Vec<_>>(), "edges": edges.collect::<Vec<_>>()})
}

/// Paints a flowchart whose routes are given, as TALA's are. Where they lead alike edges over one
/// line, one of them draws it (`docs/diagrams/flowchart.md#merged-edges`).
pub(super) fn paint(
    input: &Flowchart<'_, '_>,
    measured: &mut Measured,
    config: &Config<'_>,
    animation: Option<Animation>,
    overridden: &dyn Fn(&str) -> bool,
) -> Result<String, RenderError> {
    if super::merge::wanted(config) {
        super::merge::join_routed(&mut measured.data);
    }
    super::paint_measured(input, measured, config, animation, overridden)
}

/// Paints captured node boxes, routes and label centers through the normal SVG painter.
///
/// # Errors
/// Returns an error if the geometry does not cover the measured graph, or painting fails.
pub fn paint_captured(input: &Flowchart<'_, '_>, capture: Value) -> Result<String, RenderError> {
    let capture: Geometry = serde_json::from_value(capture)
        .map_err(|error| RenderError::Layout(format!("invalid pilot geometry: {error}")))?;
    let mut measured = super::measure(input, false)?;
    let config = Config::of(input);
    apply(&mut measured, capture, &config, true)?;
    paint(input, &mut measured, &config, None, &|_| false)
}

/// Measures a layout call after text measurement, without serializing or painting the result.
/// The timer includes the engine adapter and application of the layout to the measured graph.
///
/// # Errors
/// Returns the flowchart's normal measurement and layout errors.
pub fn layout_time_ns(input: &Flowchart<'_, '_>, tala: bool) -> Result<u128, RenderError> {
    let mut measured = super::measure(input, !tala)?;
    let config = Config::of(input);
    let start = Instant::now();
    if tala {
        #[cfg(feature = "tala")]
        super::tala::lay_out(&mut measured, &config)?;
        #[cfg(not(feature = "tala"))]
        return Err(RenderError::Layout("TALA requires tala".to_owned()));
    } else {
        pipeline::lay_out_for_render(&mut measured, &config)?;
    }
    Ok(start.elapsed().as_nanos())
}

#[derive(Deserialize)]
struct Geometry {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
struct Edge {
    id: String,
    points: Vec<Position>,
    label: Option<Position>,
    #[serde(skip)]
    is_curve: bool,
}

#[derive(Deserialize)]
struct Position {
    x: f64,
    y: f64,
}

impl From<Position> for Point {
    fn from(position: Position) -> Self {
        Self::new(position.x, position.y)
    }
}

/// Applies a layout's geometry to the measured diagram; with `compact`, tightens its empty
/// corridors afterwards, which moves the nodes.
fn apply(
    measured: &mut Measured,
    capture: Geometry,
    config: &Config<'_>,
    compact: bool,
) -> Result<bool, RenderError> {
    let node_count = capture.nodes.len();
    let edge_count = capture.edges.len();
    let mut nodes: HashMap<_, _> = capture
        .nodes
        .into_iter()
        .map(|node| (node.id.clone(), node))
        .collect();
    let mut edges: HashMap<_, _> = capture
        .edges
        .into_iter()
        .map(|edge| (edge.id.clone(), edge))
        .collect();
    if nodes.len() != node_count
        || edges.len() != edge_count
        || node_count != measured.data.nodes.len()
        || edge_count != measured.data.edges.len()
    {
        return Err(RenderError::Layout(
            "layout geometry has the wrong node or edge IDs".to_owned(),
        ));
    }
    let mut outlines = HashMap::new();
    for node in &mut measured.data.nodes {
        let geometry = nodes
            .remove(&node.id)
            .ok_or_else(|| missing("node", &node.id))?;
        if geometry.width < 0.0 || geometry.height < 0.0 {
            return Err(RenderError::Layout(format!(
                "negative layout dimensions for node {:?}",
                node.id
            )));
        }
        let resized = node.width != Some(geometry.width) || node.height != Some(geometry.height);
        node.x = Some(geometry.x + geometry.width / 2.0);
        node.y = Some(geometry.y + geometry.height / 2.0);
        node.width = Some(geometry.width);
        node.height = Some(geometry.height);
        let ports = shapes::tala_ports(node);
        if resized && !node.is_group {
            let shape = measured
                .shapes
                .get_mut(&node.id)
                .ok_or_else(|| missing("shape", &node.id))?;
            let measured_box = shape.bbox.browser();
            let symbol = matches!(ports, TalaPorts::Symbol(_));
            if !symbol
                && (geometry.width + FIT < measured_box.width
                    || geometry.height + FIT < measured_box.height)
            {
                return Err(label_does_not_fit(&node.id));
            }
            // A symbol draws no label to grow and keeps its size. Every other shape grows; the
            // rectangles TALA places its own ports on always fill the box.
            let redrawn = match &shape.label {
                Some(label) if !symbol => {
                    redraw(node, shape, label, config, geometry.width, geometry.height)?
                }
                _ => None,
            };
            if let Some(redrawn) = redrawn {
                *shape = redrawn;
            }
        }
        if !node.is_group
            && matches!(ports, TalaPorts::Outline(_) | TalaPorts::Symbol(_))
            && let Some(shape) = measured.shapes.get(&node.id)
        {
            let center = Point::new(
                geometry.x + geometry.width / 2.0,
                geometry.y + geometry.height / 2.0,
            );
            // Some shapes draw off their own center, such as the bucket below its rim. Center the
            // drawing in the box, where the edge ends meet its outline.
            let drawn = shape.bbox.center();
            node.x = Some(center.x - drawn.x);
            node.y = Some(center.y - drawn.y);
            let outline = drawn_outline(shape, Point::new(center.x - drawn.x, center.y - drawn.y));
            outlines.insert(node.id.as_str(), (outline, center));
        }
    }
    for edge in &mut measured.data.edges {
        let geometry = edges
            .remove(&edge.id)
            .ok_or_else(|| missing("edge", &edge.id))?;
        if geometry.points.len() < 2 {
            return Err(RenderError::Layout(format!(
                "layout is missing a route for edge {:?}",
                edge.id
            )));
        }
        if geometry.is_curve && !(geometry.points.len() - 1).is_multiple_of(3) {
            return Err(RenderError::Layout(format!(
                "invalid cubic controls for TALA edge {:?}",
                edge.id
            )));
        }
        edge.points = geometry.points.into_iter().map(Point::from).collect();
        if let Some((outline, center)) = outlines.get(edge.end.as_str()) {
            attach(&mut edge.points, outline, *center, geometry.is_curve);
        }
        if let Some((outline, center)) = outlines.get(edge.start.as_str()) {
            edge.points.reverse();
            attach(&mut edge.points, outline, *center, geometry.is_curve);
            edge.points.reverse();
        }
        edge.cubic_route = geometry.is_curve;
        let curve = if edge.start == edge.end {
            "linear"
        } else {
            "rounded"
        };
        edge.curve = Some(curve.to_owned());
        if let Some(label) = geometry.label {
            edge.x = Some(label.x);
            edge.y = Some(label.y);
        } else if measured.edge_labels.contains_key(&edge.id) {
            return Err(missing("edge label", &edge.id));
        }
    }
    Ok(compact && super::compact::compact(measured))
}

/// The largest difference between TALA's box and the box of a shape drawn into it.
const FIT: f64 = 0.01;

/// Draws a node's shape again around room for a larger label, so that its box fills the box
/// TALA returns. The shape handlers size an outline from the label and their padding, so the
/// outline, its corners, caps, waves and bars come out at their own proportions and stroke, as
/// for a node with a longer label, and the label keeps its text at the center of the room.
///
/// Each shape adds the room in its own way (a circle by its diagonal, a parallelogram with its
/// slant), so the room is corrected until the drawn box meets TALA's. In a box too tall for its
/// slant, a trapezoid or a parallelogram leans less. Another shape whose width follows its height,
/// such as the stadium, cannot fill a box that is taller than its proportions allow: it grows as
/// far as the box allows. `None` when the shape cannot grow by a pixel.
fn redraw(
    node: &crate::unified::data::Node,
    shape: &ShapeOutput,
    label: &LabelLayout,
    config: &Config<'_>,
    width: f64,
    height: f64,
) -> Result<Option<ShapeOutput>, RenderError> {
    let mut room = Room::new(node, shape, label, config);
    let wanted = (width - shape.bbox.width, height - shape.bbox.height);
    let mut given = wanted;
    let mut slope = (1.0, 1.0);
    let mut previous: Option<((f64, f64), (f64, f64))> = None;
    let mut best: Option<(f64, ShapeOutput)> = None;
    let keep = |drawn: ShapeOutput, best: &mut Option<(f64, ShapeOutput)>| {
        let bounds = drawn.bbox.browser();
        let fits = bounds.width <= width + FIT && bounds.height <= height + FIT;
        let area = bounds.width * bounds.height;
        if fits && best.as_ref().is_none_or(|(most, _)| area > *most) {
            *best = Some((area, drawn));
        }
        fits
    };
    // Correct the room on each axis by how much the drawn box grew with it.
    for _ in 0..8 {
        let drawn = room.draw(given)?;
        let bounds = drawn.bbox.browser();
        let gap = (width - bounds.width, height - bounds.height);
        if gap.0.abs() <= FIT && gap.1.abs() <= FIT {
            return Ok(Some(drawn));
        }
        keep(drawn, &mut best);
        if let Some((before, (drawn_x, drawn_y))) = previous {
            let rate = |now: f64, then: f64, grown: f64, current: f64| {
                let rate = grown / (now - then);
                if rate.is_finite() && rate > 0.05 {
                    rate
                } else {
                    current
                }
            };
            slope = (
                rate(given.0, before.0, bounds.width - drawn_x, slope.0),
                rate(given.1, before.1, bounds.height - drawn_y, slope.1),
            );
        }
        previous = Some((given, (bounds.width, bounds.height)));
        given = (
            (given.0 + gap.0 / slope.0).max(room.narrowest),
            (given.1 + gap.1 / slope.1).max(0.0),
        );
    }
    if shapes::is_slanted(node) {
        // The sides lean by half of the height, which the box has no room for beside the label.
        // They lean as far as the text allows instead.
        room.node.widest = Some(width);
        return room.draw((room.narrowest, given.1)).map(Some);
    }
    // The box cannot be met: grow the room in proportion, then along each axis alone, as far as
    // the drawn box still fits.
    let mut reached = (0.0, 0.0);
    for direction in [
        (wanted.0.max(0.0), wanted.1.max(0.0)),
        (wanted.0.max(0.0), 0.0),
        (0.0, wanted.1.max(0.0)),
    ] {
        let (mut low, mut high) = (0.0, 2.0);
        for _ in 0..16 {
            let middle = f64::midpoint(low, high);
            let given = (
                reached.0 + direction.0 * middle,
                reached.1 + direction.1 * middle,
            );
            if keep(room.draw(given)?, &mut best) {
                low = middle;
            } else {
                high = middle;
            }
        }
        reached = (reached.0 + direction.0 * low, reached.1 + direction.1 * low);
    }
    // A shape that grows by less than a pixel keeps its measured drawing.
    let measured = shape.bbox.browser();
    Ok(best.map(|(_, drawn)| drawn).filter(|drawn| {
        let bounds = drawn.bbox.browser();
        bounds.width > measured.width + 1.0 || bounds.height > measured.height + 1.0
    }))
}

/// A shape drawn around room for a larger label than its own.
struct Room<'a> {
    node: crate::unified::data::Node,
    shape: &'a ShapeOutput,
    label: LabelLayout,
    config: &'a Config<'a>,
    /// The least room across the label: a label widened to the node's minimum width can give back
    /// what its text does not take, for a shape that grows wider with its height.
    narrowest: f64,
}

impl<'a> Room<'a> {
    fn new(
        node: &crate::unified::data::Node,
        shape: &'a ShapeOutput,
        label: &LabelLayout,
        config: &'a Config<'a>,
    ) -> Self {
        // The node as the measure step drew it, before it took the size of its box, with the
        // room in place of its minimum width.
        let mut node = node.clone();
        node.width = None;
        node.height = None;
        node.min_width = None;
        let label = label.clone();
        let text = label
            .lines
            .iter()
            .map(|line| line.width)
            .fold(0.0, f64::max);
        Self {
            narrowest: (text - label.bbox.width).min(0.0),
            node,
            shape,
            label,
            config,
        }
    }

    /// The shape drawn around its label with `room` more width and height. The room grows as the
    /// label's own box would for more text: around its center across, as a flowchart centers
    /// every node label, and down from its top. The label keeps its text and moves to the center
    /// of the room.
    fn draw(&self, room: (f64, f64)) -> Result<ShapeOutput, RenderError> {
        let own = self.label.bbox;
        let mut grown = self.label.clone();
        grown.bbox = BBox::new(
            own.x - room.0 / 2.0,
            own.y,
            own.width + room.0,
            own.height + room.1,
        );
        let mut drawn = shapes::draw(&ShapeInput {
            node: &self.node,
            label: Some(&grown),
            config: self.config,
            dir: None,
        })?;
        let (center, own_center) = (grown.bbox.center(), own.center());
        drawn.label_offset = self
            .shape
            .label_offset
            .and(drawn.label_offset)
            .map(|offset| {
                Point::new(
                    offset.x + center.x - own_center.x,
                    offset.y + center.y - own_center.y,
                )
            });
        drawn.label.clone_from(&self.shape.label);
        Ok(drawn)
    }
}

/// The outline edges meet, for a node at `position`, as the shape is drawn: a circle or an
/// ellipse around the node's origin, every other outline around the center of the shape's box.
fn drawn_outline(shape: &ShapeOutput, position: Point) -> Outline {
    let center = match shape.intersect {
        Intersect::Circle { .. } | Intersect::Ellipse { .. } => position,
        _ => {
            let drawn = shape.bbox.center();
            Point::new(position.x + drawn.x, position.y + drawn.y)
        }
    };
    Outline::new(
        &shape.intersect,
        shape.bbox.width,
        shape.bbox.height,
        center,
    )
}

/// The lines the edges of a node end on.
struct Outline {
    /// The outline of the drawing, a closed line.
    drawing: Vec<Point>,
    /// The box of the caption below the drawing, if it has one. No edge ends on its upper side,
    /// which faces the drawing: beside a narrow drawing, that end would point at nothing.
    caption: Option<BBox>,
}

impl Outline {
    /// The outline of an intersect around `center`, for a box of this size.
    fn new(intersect: &Intersect, width: f64, height: f64, center: Point) -> Self {
        let caption = match intersect {
            Intersect::Captioned { caption, .. } => Some(*caption),
            _ => None,
        };
        Self {
            drawing: outline(intersect, width, height)
                .into_iter()
                .map(|point| Point::new(center.x + point.x, center.y + point.y))
                .collect(),
            caption: caption.map(|caption| {
                BBox::new(
                    center.x + caption.x,
                    center.y + caption.y,
                    caption.width,
                    caption.height,
                )
            }),
        }
    }

    /// Where the line from `from` through `to` first meets the drawing or the caption.
    fn meets(&self, from: Point, to: Point) -> Option<Point> {
        let drawing = crossing(&self.drawing, from, to);
        let caption = self.caption.and_then(|caption| {
            let corners = [
                Point::new(caption.x, caption.y),
                Point::new(caption.right(), caption.y),
                Point::new(caption.right(), caption.bottom()),
                Point::new(caption.x, caption.bottom()),
            ];
            crossing(&corners, from, to).filter(|_| from.y > caption.y)
        });
        match (drawing, caption) {
            (Some(drawing), Some(caption)) if from.distance(caption) < from.distance(drawing) => {
                Some(caption)
            }
            (Some(drawing), _) => Some(drawing),
            (None, caption) => caption,
        }
    }

    /// The distance of a point from the lines an edge may end on.
    #[cfg(any(test, feature = "tala"))]
    fn distance(&self, point: Point) -> f64 {
        let drawing = self
            .drawing
            .iter()
            .zip(self.drawing.iter().cycle().skip(1))
            .map(|(&first, &second)| segment_distance(point, first, second))
            .fold(f64::INFINITY, f64::min);
        let Some(caption) = self.caption else {
            return drawing;
        };
        let sides = [
            Point::new(caption.x, caption.y),
            Point::new(caption.x, caption.bottom()),
            Point::new(caption.right(), caption.bottom()),
            Point::new(caption.right(), caption.y),
        ];
        sides
            .windows(2)
            .map(|side| segment_distance(point, side[0], side[1]))
            .fold(drawing, f64::min)
    }
}

// TALA places ports on the box or on its own outline for a shape. Move the end of the route
// to the first crossing of the drawn outline on the terminal segment, extended into the box when
// the port stops short of the outline, before the painter pulls back the arrowhead. When the
// extension misses the outline, the route continues from the port to the outline towards the
// center. A cubic route keeps its control points and only moves its end.
fn attach(points: &mut Vec<Point>, outline: &Outline, center: Point, is_curve: bool) {
    let last = points.len() - 1;
    let (adjacent, end) = (points[last - 1], points[last]);
    if let Some(attachment) = outline.meets(adjacent, end) {
        points[last] = attachment;
    } else if let Some(attachment) = outline.meets(end, center) {
        if is_curve {
            points[last] = attachment;
        } else {
            points.push(attachment);
        }
    }
}

fn crossing(outline: &[Point], adjacent: Point, end: Point) -> Option<Point> {
    let dx = end.x - adjacent.x;
    let dy = end.y - adjacent.y;
    if dx == 0.0 && dy == 0.0 {
        return Some(end);
    }
    let mut nearest = f64::INFINITY;
    let mut attachment = None;
    for (&first, &second) in outline.iter().zip(outline.iter().cycle().skip(1)) {
        let side_x = second.x - first.x;
        let side_y = second.y - first.y;
        let cross = dx * side_y - dy * side_x;
        if cross == 0.0 {
            continue;
        }
        let x = first.x - adjacent.x;
        let y = first.y - adjacent.y;
        let along_side = (x * dy - y * dx) / cross;
        let along_route = (x * side_y - y * side_x) / cross;
        if (0.0..=1.0).contains(&along_side) && (0.0..nearest).contains(&along_route) {
            nearest = along_route;
            attachment = Some(Point::new(
                adjacent.x + along_route * dx,
                adjacent.y + along_route * dy,
            ));
        }
    }
    attachment
}

/// The drawn outline of a node's intersect as a polygon around the center of a box of this size.
/// Polygon points move to the box as `intersect-polygon.js` moves them; curves become chords.
fn outline(intersect: &Intersect, width: f64, height: f64) -> Vec<Point> {
    const CHORDS: usize = 128;
    let (w, h) = (width / 2.0, height / 2.0);
    let arc = |cx: f64, cy: f64, rx: f64, ry: f64, from: f64, to: f64| {
        (0..=CHORDS / 2).map(move |step| {
            let angle = from + (to - from) * step as f64 / (CHORDS / 2) as f64;
            let (sin, cos) = ferrigura_jsmath::sin_cos(angle);
            Point::new(cx + rx * cos, cy + ry * sin)
        })
    };
    let half = std::f64::consts::PI;
    match intersect {
        Intersect::Rect => vec![
            Point::new(-w, -h),
            Point::new(w, -h),
            Point::new(w, h),
            Point::new(-w, h),
        ],
        Intersect::Circle { radius } => arc(0.0, 0.0, *radius, *radius, 0.0, half)
            .chain(arc(0.0, 0.0, *radius, *radius, half, 2.0 * half))
            .collect(),
        Intersect::Ellipse { rx, ry } => arc(0.0, 0.0, *rx, *ry, 0.0, half)
            .chain(arc(0.0, 0.0, *rx, *ry, half, 2.0 * half))
            .collect(),
        Intersect::Polygon { points } => {
            let min_x = points.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            let min_y = points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
            points
                .iter()
                .map(|p| Point::new(p.x - min_x - w, p.y - min_y - h))
                .collect()
        }
        // The caps bulge out of the box's top and bottom, or out of its sides.
        Intersect::Cylinder { rx, ry } => arc(0.0, -h + ry, *rx, *ry, half, 2.0 * half)
            .chain(arc(0.0, h - ry, *rx, *ry, 0.0, half))
            .collect(),
        // The drawing's own outline, in its own size; [`Outline`] holds the caption.
        Intersect::Captioned {
            outline: drawing,
            size,
            ..
        } => outline(drawing, size.0, size.1),
        Intersect::TiltedCylinder { rx, ry } => arc(w - rx, 0.0, *rx, *ry, -half / 2.0, half / 2.0)
            .chain(arc(-w + rx, 0.0, *rx, *ry, half / 2.0, 1.5 * half))
            .collect(),
    }
}

/// The shape name TALA receives for a node: its own name, or the port policy that stands for it.
#[cfg(feature = "tala")]
pub(super) fn tala_shape(node: &crate::unified::data::Node) -> String {
    match shapes::tala_ports(node) {
        TalaPorts::Own => node.shape.clone(),
        TalaPorts::Outline(name) | TalaPorts::Symbol(name) => name.to_owned(),
    }
}

/// The direction of a node as TALA reads it. TALA places a subgraph without a direction of its
/// own with no preferred direction, so a subgraph takes its nearest ancestor's direction, as it
/// does with ELK.
pub(super) fn tala_direction(
    data: &crate::unified::data::LayoutData,
    node: &crate::unified::data::Node,
) -> Option<String> {
    let own = |node: &crate::unified::data::Node| node.dir.clone().filter(|dir| !dir.is_empty());
    if !node.is_group {
        return own(node);
    }
    let mut current = node;
    for _ in 0..data.nodes.len() {
        if let Some(dir) = own(current) {
            return Some(dir);
        }
        match current
            .parent_id
            .as_ref()
            .and_then(|parent| data.nodes.iter().find(|node| &node.id == parent))
        {
            Some(parent) => current = parent,
            None => break,
        }
    }
    Some(data.direction.clone()).filter(|dir| !dir.is_empty())
}

fn label_does_not_fit(id: &str) -> RenderError {
    RenderError::Layout(format!(
        "layout dimensions are too small for the measured label of node {id:?}"
    ))
}

#[cfg(feature = "tala")]
impl From<ferrigura_tala::NodeGeometry> for Node {
    fn from(node: ferrigura_tala::NodeGeometry) -> Self {
        Self {
            id: node.id,
            x: node.x,
            y: node.y,
            width: node.width,
            height: node.height,
        }
    }
}

#[cfg(feature = "tala")]
impl Edge {
    fn native(edge: ferrigura_tala::EdgeGeometry, is_curve: bool) -> Self {
        let position = |point: ferrigura_tala::Point| Position {
            x: point.x,
            y: point.y,
        };
        Self {
            id: edge.id,
            points: edge.points.into_iter().map(position).collect(),
            label: edge.label.map(position),
            is_curve,
        }
    }
}

/// Paints one completed source layout while preserving its explicit curve controls.
///
/// # Errors
/// Returns an error when the layout does not match the measured diagram or cannot be painted.
#[cfg(feature = "tala")]
pub fn paint_source_layout(
    input: &Flowchart<'_, '_>,
    layout: ferrigura_tala::source_engine::SourceLayout,
) -> Result<String, RenderError> {
    let mut measured = super::measure(input, false)?;
    let config = Config::of(input);
    apply_source_native(&mut measured, layout, &config)?;
    paint(input, &mut measured, &config, None, &|_| false)
}

#[cfg(feature = "tala")]
pub(super) fn apply_source_native(
    measured: &mut Measured,
    layout: ferrigura_tala::source_engine::SourceLayout,
    config: &Config<'_>,
) -> Result<bool, RenderError> {
    let (candidate, grid) = placed(measured, layout, config, true)?;
    *measured = candidate;
    Ok(grid)
}

/// [`apply_source_native`] for a layout with pinned nodes, which keeps every node where the
/// engine put it.
#[cfg(feature = "tala")]
pub(super) fn apply_source_pinned(
    measured: &mut Measured,
    layout: ferrigura_tala::source_engine::SourceLayout,
    config: &Config<'_>,
) -> Result<bool, RenderError> {
    let (candidate, grid) = placed(measured, layout, config, false)?;
    *measured = candidate;
    Ok(grid)
}

/// The measured diagram with a layout applied, and whether its nodes ended up on a compact grid,
/// which only `compact` asks for.
#[cfg(feature = "tala")]
pub(super) fn placed(
    measured: &Measured,
    layout: ferrigura_tala::source_engine::SourceLayout,
    config: &Config<'_>,
    compact: bool,
) -> Result<(Measured, bool), RenderError> {
    let mut candidate = measured.clone();
    // Source projection only omits validated sequence-defining edges.
    let retained: std::collections::HashSet<_> = layout
        .edges
        .iter()
        .map(|edge| edge.geometry.id.as_str())
        .collect();
    candidate
        .data
        .edges
        .retain(|edge| retained.contains(edge.id.as_str()));
    candidate
        .edge_labels
        .retain(|id, _| retained.contains(id.as_str()));

    let nodes = layout
        .nodes
        .into_iter()
        .map(|node| Node::from(node.geometry))
        .collect();
    let edges = layout
        .edges
        .into_iter()
        .map(|edge| Edge::native(edge.geometry, edge.is_curve))
        .collect();
    let grid = apply(&mut candidate, Geometry { nodes, edges }, config, compact)?;
    Ok((candidate, grid))
}

fn missing(kind: &str, id: &str) -> RenderError {
    RenderError::Layout(format!("layout geometry is missing {kind} {id:?}"))
}

/// A node's label as a laid-out flowchart draws it, for tests.
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct LabelFit {
    /// The node's ID.
    pub id: String,
    /// The text of each line of the label, top to bottom.
    pub lines: Vec<String>,
    /// The width of the widest line.
    pub text_width: f64,
    /// The label's box, in the node's coordinates.
    pub label: BBox,
    /// The box of the shape's outline without its label, in the node's coordinates.
    pub outline: BBox,
}

/// Lays a flowchart out with ELK, or with TALA when `tala` is set, and reports the label of every
/// node that draws one. For tests; not part of the interface.
///
/// # Errors
/// Returns measurement or layout failures.
#[doc(hidden)]
pub fn label_fits(input: &Flowchart<'_, '_>, tala: bool) -> Result<Vec<LabelFit>, RenderError> {
    let config = Config::of(input);
    let lay_out = |measured: &mut Measured| {
        if tala {
            #[cfg(feature = "tala")]
            return super::tala::lay_out(measured, &config).map(|_| ());
            #[cfg(not(feature = "tala"))]
            return Err(RenderError::Layout("TALA is not in this build".to_owned()));
        }
        pipeline::lay_out_for_render(measured, &config)
    };
    let measured = super::measure(input, !tala)
        .and_then(|mut measured| lay_out(&mut measured).map(|()| measured));
    measured.map(|measured| {
        measured
            .data
            .nodes
            .iter()
            .filter(|node| !node.is_group)
            .filter_map(|node| {
                let shape = measured.shapes.get(&node.id);
                shape.and_then(|shape| shape.label.as_ref().map(|label| (node, shape, label)))
            })
            .map(|(node, shape, label)| {
                let offset = shape.label_offset.unwrap_or_default();
                LabelFit {
                    id: node.id.clone(),
                    lines: label
                        .lines
                        .iter()
                        .map(|line| line.runs.iter().map(|run| run.text.as_str()).collect())
                        .collect(),
                    text_width: label
                        .lines
                        .iter()
                        .map(|line| line.width)
                        .fold(0.0, f64::max),
                    label: BBox::new(
                        label.bbox.x + offset.x,
                        label.bbox.y + offset.y,
                        label.bbox.width,
                        label.bbox.height,
                    ),
                    outline: shape.element,
                }
            })
            .collect()
    })
}

/// Returns the native routes used by the comparison page.
///
/// # Errors
/// Returns measurement or layout failures.
#[cfg(feature = "tala")]
pub fn tala_geometry(input: &Flowchart<'_, '_>) -> Result<Value, RenderError> {
    let mut measured = super::measure(input, false)?;
    super::tala::lay_out(&mut measured, &Config::of(input))?;
    Ok(export_geometry(&measured))
}

/// Lays a flowchart out with TALA and measures how far each edge end lies from the drawn outline
/// of a node that TALA lays out as another shape, such as its bounding box: one entry per end,
/// with the edge ID, the node ID and the distance. For tests; not part of the interface.
///
/// # Errors
/// Returns measurement or layout failures.
#[doc(hidden)]
#[cfg(feature = "tala")]
pub fn tala_outline_gaps(
    input: &Flowchart<'_, '_>,
) -> Result<Vec<(String, String, f64)>, RenderError> {
    let mut measured = super::measure(input, false)?;
    super::tala::lay_out(&mut measured, &Config::of(input))?;
    Ok(outline_gaps(&measured))
}

/// What a TALA layout draws, for tests: the painted SVG, the gaps of
/// [`tala_outline_gaps`], and for every node that is not a subgraph its ID, the box TALA returns
/// as `(x, y, width, height)` from its top-left corner, and the size of its drawn shape, centered
/// in that box, as `(width, height)`.
#[doc(hidden)]
#[cfg(feature = "tala")]
pub type TalaReport = (
    String,
    Vec<(String, String, f64)>,
    Vec<(String, (f64, f64, f64, f64), (f64, f64))>,
);

/// Lays a flowchart out with TALA once and reports what it draws. For tests; not part of the
/// interface.
///
/// # Errors
/// Returns measurement, layout or painting failures.
#[doc(hidden)]
#[cfg(feature = "tala")]
pub fn tala_report(input: &Flowchart<'_, '_>) -> Result<TalaReport, RenderError> {
    let mut measured = super::measure(input, false)?;
    let config = Config::of(input);
    super::tala::lay_out(&mut measured, &config)?;
    let boxes = measured
        .data
        .nodes
        .iter()
        .filter(|node| !node.is_group)
        .filter_map(|node| {
            let shape = measured.shapes.get(&node.id)?;
            let (width, height) = (
                node.width.unwrap_or_default(),
                node.height.unwrap_or_default(),
            );
            // The drawing of an outline or a symbol is centered in the box, off the node's origin.
            let drawn = match shapes::tala_ports(node) {
                TalaPorts::Own => Point::new(0.0, 0.0),
                TalaPorts::Outline(_) | TalaPorts::Symbol(_) => shape.bbox.center(),
            };
            let x = node.x.unwrap_or_default() + drawn.x - width / 2.0;
            let y = node.y.unwrap_or_default() + drawn.y - height / 2.0;
            Some((
                node.id.clone(),
                (x, y, width, height),
                (shape.bbox.width, shape.bbox.height),
            ))
        })
        .collect();
    // Of the routes as TALA has them, before the painting joins them.
    let gaps = outline_gaps(&measured);
    let svg = paint(input, &mut measured, &config, None, &|_| false)?;
    Ok((svg, gaps, boxes))
}

#[cfg(feature = "tala")]
fn outline_gaps(measured: &Measured) -> Vec<(String, String, f64)> {
    let mut gaps = Vec::new();
    for edge in &measured.data.edges {
        let ends = [
            (&edge.start, edge.points.first()),
            (&edge.end, edge.points.last()),
        ];
        for (id, end) in ends {
            let (Some(node), Some(shape), Some(&end)) = (
                measured.data.nodes.iter().find(|node| &node.id == id),
                measured.shapes.get(id),
                end,
            ) else {
                continue;
            };
            if node.is_group
                || !matches!(
                    shapes::tala_ports(node),
                    TalaPorts::Outline(_) | TalaPorts::Symbol(_)
                )
            {
                continue;
            }
            let center = Point::new(node.x.unwrap_or_default(), node.y.unwrap_or_default());
            let gap = drawn_outline(shape, center).distance(end);
            gaps.push((edge.id.clone(), id.clone(), gap));
        }
    }
    gaps
}

#[cfg(any(test, feature = "tala"))]
fn segment_distance(point: Point, first: Point, second: Point) -> f64 {
    let (dx, dy) = (second.x - first.x, second.y - first.y);
    let length = dx * dx + dy * dy;
    let along = if length == 0.0 {
        0.0
    } else {
        (((point.x - first.x) * dx + (point.y - first.y) * dy) / length).clamp(0.0, 1.0)
    };
    point.distance(Point::new(first.x + along * dx, first.y + along * dy))
}

/// Checks the unconstrained native engine against the pinned Go captures.
///
/// # Errors
/// Returns measurement, layout or painting failures.
#[cfg(feature = "tala")]
pub fn reference_tala(input: &Flowchart<'_, '_>) -> Result<String, RenderError> {
    let mut measured = super::measure(input, false)?;
    let config = Config::of(input);
    let graph = super::tala::graph_of(&measured);
    let layout = ferrigura_tala::layout_with_presentation(&graph)
        .map_err(|error| RenderError::Layout(error.to_string()))?;
    apply_source_native(&mut measured, layout, &config)?;
    paint(input, &mut measured, &config, None, &|_| false)
}

#[cfg(test)]
mod tests {
    use ferrigura_model::config::MermaidConfig;
    use ferrigura_model::theme::{Theme, ThemeTokens};

    use super::*;
    use crate::context::{Globals, ThemeView};
    use crate::unified::data::{LayoutData, Node as Vertex};
    use crate::unified::geom::CenterBox;

    /// Measures a flowchart and hands the measured diagram to `check` with its configuration.
    fn with_measured<R>(source: &str, check: impl FnOnce(Measured, &Config<'_>) -> R) -> R {
        with_input(source, |input| {
            let measured = super::super::measure(input, false).expect("measures");
            check(measured, &Config::of(input))
        })
    }

    /// Parses a flowchart and hands its rendering context to `check`.
    fn with_input<R>(source: &str, check: impl FnOnce(&Flowchart<'_, '_>) -> R) -> R {
        let diagram = ferrigura_syntax::flowchart::parse(source).expect("parses");
        let config = MermaidConfig::default();
        let globals = Globals::of(&config);
        let light = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
        let section = Section::of(&config);
        let input = Context {
            fonts: None,
            diagram: &diagram,
            id: "pilot",
            theme: ThemeView {
                light: &light,
                dark: None,
            },
            globals: &globals,
            section: &section,
        };
        check(&input)
    }

    /// The label of node `id` as [`label_fits`] reports it after an ELK layout.
    fn label_fit(source: &str, id: &str) -> LabelFit {
        with_input(source, |input| label_fits(input, false))
            .expect("lays out")
            .into_iter()
            .find(|fit| fit.id == id)
            .expect("the node draws a label")
    }

    /// A flowchart from `direction` with `node` named `H` and `edges` edges out of it.
    fn hub(direction: &str, node: &str, edges: usize) -> String {
        let mut source = format!("flowchart {direction}\n  {node}\n");
        for index in 0..edges {
            source.push_str(&format!("  H --> O{index}[Out]\n"));
        }
        source
    }

    // A hexagon from left to right grows taller for the edges of its busiest side; its label keeps
    // its lines, inside the outline, and no line holds a single character.
    #[test]
    fn a_hexagon_hub_keeps_the_lines_of_its_label() {
        let node =
            "H{{\"<u>under</u> <s>strike</s><br/>H<sub>2</sub>O x<sup>2</sup> <b>bold</b>\"}}";
        let own = label_fit(&hub("LR", node, 0), "H");
        let fit = label_fit(&hub("LR", node, 9), "H");
        // A fork draws no label, so it reports none.
        let fork = hub("LR", "H[Hub]\n  H --> F@{ shape: fork }", 0);
        let fits = with_input(&fork, |input| label_fits(input, false)).expect("lays out");
        assert!(fits.iter().all(|fit| fit.id != "F"), "{fits:?}");
        assert_eq!(fit.lines, own.lines);
        assert_eq!(fit.lines.len(), 2, "{:?}", fit.lines);
        assert!((fit.text_width - own.text_width).abs() < 0.01);
        // Nine edges: eight pitches of 20 and a margin of 24 at both ends.
        assert!(fit.outline.height >= 208.0 - 0.5, "{:?}", fit.outline);
        assert!(
            fit.outline.width >= own.outline.width - 0.5,
            "{:?}",
            fit.outline
        );
        assert!(fit.label.x >= fit.outline.x && fit.label.right() <= fit.outline.right());
    }

    // A box that grows wider for its edges wraps its label at the room inside it, where that
    // takes fewer lines, and stays as wide as it grew.
    #[test]
    fn a_box_grown_wider_wraps_its_label_at_its_room() {
        // Nineteen edges: eighteen pitches of 20 and a margin of 24 at both ends.
        let node = "H[Prepare the data for the next step]";
        let own = label_fit(&hub("TB", node, 0), "H");
        let fit = label_fit(&hub("TB", node, 19), "H");
        assert!(fit.lines.len() < own.lines.len(), "{:?}", fit.lines);
        assert!((fit.outline.width - 408.0).abs() < 0.5, "{:?}", fit.outline);
        assert!(fit.label.x >= fit.outline.x && fit.label.right() <= fit.outline.right());
        // A label that takes no fewer lines keeps its own.
        let short = label_fit(&hub("TB", "H[Hub]", 19), "H");
        assert_eq!(short.lines, ["Hub"]);
        // A shape that takes no size of its own stays as it is, with its label.
        let own = label_fit(
            &hub("TB", "H([Prepare the data for the next step])", 0),
            "H",
        );
        let fit = label_fit(
            &hub("TB", "H([Prepare the data for the next step])", 19),
            "H",
        );
        assert_eq!(fit.lines, own.lines);
    }

    #[cfg(not(feature = "tala"))]
    #[test]
    fn label_fits_need_tala_for_a_tala_layout() {
        let source = hub("LR", "H[Hub]", 0);
        assert!(with_input(&source, |input| label_fits(input, true)).is_err());
    }

    /// A layout of the measured nodes on a diagonal, so that no route is rectilinear and nothing
    /// compacts: each node in the box `size` gives it from its measured size, with straight
    /// routes between the centers. Returns the layout and the center of every box.
    fn diagonal(
        measured: &Measured,
        size: impl Fn(&str, (f64, f64)) -> (f64, f64),
    ) -> (Geometry, HashMap<String, Point>) {
        let mut centers = HashMap::new();
        let nodes = measured
            .data
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let measured = (node.width.unwrap(), node.height.unwrap());
                let (width, height) = size(&node.id, measured);
                let center = Point::new(300.0 * index as f64, 200.0 * index as f64);
                centers.insert(node.id.clone(), center);
                Node {
                    id: node.id.clone(),
                    x: center.x - width / 2.0,
                    y: center.y - height / 2.0,
                    width,
                    height,
                }
            })
            .collect();
        let edges = measured
            .data
            .edges
            .iter()
            .map(|edge| {
                let (start, end) = (centers[&edge.start], centers[&edge.end]);
                Edge {
                    id: edge.id.clone(),
                    points: vec![
                        Position {
                            x: start.x,
                            y: start.y,
                        },
                        Position { x: end.x, y: end.y },
                    ],
                    label: Some(Position {
                        x: f64::midpoint(start.x, end.x),
                        y: f64::midpoint(start.y, end.y),
                    }),
                    is_curve: false,
                }
            })
            .collect();
        (Geometry { nodes, edges }, centers)
    }

    fn vertex<'a>(measured: &'a Measured, id: &str) -> &'a Vertex {
        measured
            .data
            .nodes
            .iter()
            .find(|node| node.id == id)
            .unwrap()
    }

    /// The distance of a point from the outline of a node as it is drawn.
    fn gap(measured: &Measured, id: &str, point: Point) -> f64 {
        let node = vertex(measured, id);
        let position = Point::new(node.x.unwrap(), node.y.unwrap());
        drawn_outline(&measured.shapes[id], position).distance(point)
    }

    /// Asserts that every edge end at a node of `ids` lies on its drawn outline.
    fn assert_ends_on_outlines(measured: &Measured, ids: &[&str]) {
        for edge in &measured.data.edges {
            for (id, end) in [
                (&edge.start, edge.points[0]),
                (&edge.end, edge.points[edge.points.len() - 1]),
            ] {
                if ids.contains(&id.as_str()) {
                    let gap = gap(measured, id, end);
                    assert!(gap < 0.01, "{} ends {gap} from {id}", edge.id);
                }
            }
        }
    }

    // TALA grows a node's box to give its edges room. The shape is drawn again for that box, as
    // for a longer label, and the edges end on the outline it draws.
    #[test]
    fn a_grown_box_is_filled_by_the_shape_drawn_again() {
        let source = "flowchart LR\n  A[Start] --> H{{Hub}}\n  H --> C((Circle))\n  H --> D@{ shape: doc, label: \"Doc\" }\n  C --> D";
        with_measured(source, |mut measured, config| {
            let before = measured.shapes.clone();
            let (layout, centers) = diagonal(&measured, |id, (width, height)| match id {
                "A" => (width + 20.0, height + 10.0),
                // A circle fills a square box.
                "C" => (width + 30.0, height + 30.0),
                _ => (width + 40.0, height + 24.0),
            });
            let boxes: HashMap<_, _> = layout
                .nodes
                .iter()
                .map(|node| (node.id.clone(), (node.width, node.height)))
                .collect();
            assert!(!apply(&mut measured, layout, config, true).expect("applies"));
            for id in ["A", "H", "C", "D"] {
                let drawn = measured.shapes[id].bbox.browser();
                let (width, height) = boxes[id];
                assert!(
                    (drawn.width - width).abs() <= FIT && (drawn.height - height).abs() <= FIT,
                    "{id} draws {}x{} in {width}x{height}",
                    drawn.width,
                    drawn.height
                );
                // The label keeps its text, at the center of the box.
                assert_eq!(measured.shapes[id].label, before[id].label, "{id}");
                // The drawing is centered in the box.
                let (node, center) = (vertex(&measured, id), measured.shapes[id].bbox.center());
                assert!(
                    (node.x.unwrap() + center.x - centers[id].x).abs() < 1e-9,
                    "{id}"
                );
                assert!(
                    (node.y.unwrap() + center.y - centers[id].y).abs() < 1e-9,
                    "{id}"
                );
            }
            // The rectangle keeps TALA's ports on its box; the others end on their outlines.
            assert_eq!(measured.data.edges[0].points[0], centers["A"]);
            assert_ends_on_outlines(&measured, &["H", "C", "D"]);
            assert!(
                measured
                    .data
                    .edges
                    .iter()
                    .all(|edge| edge.points.len() == 2)
            );
        });
    }

    // A stadium's caps follow its height, so a box taller than its proportions allow is filled
    // across, and the stadium grows as tall as that width lets it. The label is wider than the
    // minimum width, which leaves no room to give back.
    #[test]
    fn a_stadium_grows_as_far_as_its_box_allows() {
        let source = "flowchart LR\n  S([A start that is wider than the minimum]) --> B[End]";
        with_measured(source, |mut measured, config| {
            let own = measured.shapes["S"].bbox.browser();
            let (layout, _) = diagonal(&measured, |id, (width, height)| match id {
                "S" => (width + 30.0, height + 60.0),
                _ => (width, height),
            });
            apply(&mut measured, layout, config, true).expect("applies");
            let drawn = measured.shapes["S"].bbox.browser();
            assert!(
                (drawn.width - (own.width + 30.0)).abs() <= 0.1,
                "{own:?} {drawn:?}"
            );
            assert!(drawn.height > own.height + 1.0, "{own:?} {drawn:?}");
            assert!(drawn.height < own.height + 60.0, "{own:?} {drawn:?}");
            assert_ends_on_outlines(&measured, &["S"]);
        });
    }

    // The sides of a trapezoid or a parallelogram lean by half of its height. In a box too tall for
    // that they lean less, so that the shape fills the box and its text still fits between them.
    #[test]
    fn a_slanted_shape_leans_less_to_fill_a_tall_box() {
        // The measure step makes `R` taller already, for the edges on its side.
        let source = "flowchart LR\n  R[/Hub<br>A second line, much wider/] --> L[\\Hub\\]\n  \
                      L --> T[/Hub\\]\n  T --> I[\\Hub/]\n  I --> R\n  R --> A & B & C & D & E & F";
        let grown = |(width, height): (f64, f64)| (width + 10.0, height + 90.0);
        with_measured(source, |mut measured, config| {
            let before = measured.shapes.clone();
            let (layout, _) = diagonal(&measured, |_, own| grown(own));
            apply(&mut measured, layout, config, true).expect("applies");
            for id in ["R", "L", "T", "I"] {
                let own = &before[id];
                let (drawn, own_box) = (&measured.shapes[id], own.bbox.browser());
                let (width, height) = grown((own_box.width, own_box.height));
                let bounds = drawn.bbox.browser();
                assert!(
                    (bounds.width - width).abs() <= FIT && (bounds.height - height).abs() <= FIT,
                    "{id} draws {}x{} in {width}x{height}",
                    bounds.width,
                    bounds.height
                );
                assert_eq!(drawn.label, own.label, "{id}");
                // The widest line would stand between the sides at the label's top and bottom too.
                let label = own.label.as_ref().expect("a label");
                let widest = label
                    .lines
                    .iter()
                    .map(|line| line.width)
                    .fold(0.0, f64::max);
                let outline = drawn_outline(drawn, Point::new(0.0, 0.0));
                let middle = drawn.bbox.center();
                for y in [-label.bbox.height / 2.0, label.bbox.height / 2.0].map(|y| middle.y + y) {
                    for outside in [-500.0, 500.0] {
                        let side = outline
                            .meets(Point::new(outside, y), Point::new(middle.x, y))
                            .expect("a side");
                        let room = (side.x - middle.x).abs() - widest / 2.0;
                        assert!(room > 0.0, "{id}: {side:?} leaves {room}");
                    }
                }
            }
            assert_ends_on_outlines(&measured, &["R", "L", "T", "I"]);
        });
    }

    // A circle grows with the narrower side of its box: one that gives it less than a pixel
    // keeps the drawing of the measure step.
    #[test]
    fn a_shape_that_cannot_grow_keeps_its_measured_drawing() {
        with_measured(
            "flowchart LR\n  C((Circle)) --> B[End]",
            |mut measured, config| {
                let own = measured.shapes["C"].clone();
                let (layout, _) = diagonal(&measured, |id, (width, height)| match id {
                    "C" => (width + 0.5, height + 40.0),
                    _ => (width, height),
                });
                apply(&mut measured, layout, config, true).expect("applies");
                assert_eq!(measured.shapes["C"].svg, own.svg);
                assert_eq!(measured.shapes["C"].bbox, own.bbox);
                assert_ends_on_outlines(&measured, &["C"]);
            },
        );
    }

    // A symbol keeps its own size at the center of the box TALA returns, larger or smaller, and
    // the edges continue from the box to its outline.
    #[test]
    fn a_symbol_keeps_its_size_at_the_center_of_its_box() {
        let source = "flowchart LR\n  A[In] --> J@{ shape: junction }\n  J --> F@{ shape: fork }\n  F --> Z@{ shape: stop }";
        with_measured(source, |mut measured, config| {
            let before = measured.shapes.clone();
            let (layout, centers) = diagonal(&measured, |id, (width, height)| match id {
                "A" => (width, height),
                "F" => (width / 2.0, height / 2.0),
                _ => (width + 40.0, height + 40.0),
            });
            apply(&mut measured, layout, config, true).expect("applies");
            for id in ["J", "F", "Z"] {
                let shape = &measured.shapes[id];
                assert_eq!(shape.bbox, before[id].bbox, "{id}");
                let node = vertex(&measured, id);
                let center = shape.bbox.center();
                assert!(
                    (node.x.unwrap() + center.x - centers[id].x).abs() < 1e-9,
                    "{id}"
                );
                assert!(
                    (node.y.unwrap() + center.y - centers[id].y).abs() < 1e-9,
                    "{id}"
                );
            }
            assert_ends_on_outlines(&measured, &["J", "F", "Z"]);
        });
    }

    // The bucket draws below its rim, off its own center: the drawing is centered in the box.
    #[test]
    fn an_off_center_drawing_is_centered_in_its_box() {
        let source = "flowchart LR\n  A[In] --> B@{ shape: bucket, label: \"Bucket\" }";
        with_measured(source, |mut measured, config| {
            assert!(measured.shapes["B"].bbox.center().y > 1.0);
            let (layout, centers) = diagonal(&measured, |id, (width, height)| match id {
                "B" => (width + 40.0, height + 24.0),
                _ => (width, height),
            });
            apply(&mut measured, layout, config, true).expect("applies");
            let center = measured.shapes["B"].bbox.center();
            let node = vertex(&measured, "B");
            assert!(center.y > 1.0);
            assert!((node.x.unwrap() + center.x - centers["B"].x).abs() < 1e-9);
            assert!((node.y.unwrap() + center.y - centers["B"].y).abs() < 1e-9);
            assert!(node.y.unwrap() < centers["B"].y);
            assert_ends_on_outlines(&measured, &["B"]);
        });
    }

    #[test]
    fn a_layout_must_name_the_measured_nodes_and_edges() {
        let source = "flowchart LR\n  A[In] --> B[Out]";
        with_measured(source, |measured, config| {
            let mut renamed = diagonal(&measured, |_, size| size).0;
            renamed.nodes[0].id = "X".to_owned();
            let error = apply(&mut measured.clone(), renamed, config, true).unwrap_err();
            assert!(error.to_string().contains("missing node \"A\""), "{error}");

            let mut renamed = diagonal(&measured, |_, size| size).0;
            renamed.edges[0].id = "X".to_owned();
            let error = apply(&mut measured.clone(), renamed, config, true).unwrap_err();
            assert!(error.to_string().contains("missing edge"), "{error}");

            // A resized node must have a measured shape to draw again.
            let mut shapeless = measured.clone();
            shapeless.shapes.remove("B");
            let grown = diagonal(&measured, |_, (width, height)| (width + 10.0, height)).0;
            let error = apply(&mut shapeless, grown, config, true).unwrap_err();
            assert!(error.to_string().contains("missing shape \"B\""), "{error}");

            // A cubic route has three points for every segment.
            let mut cubic = diagonal(&measured, |_, size| size).0;
            cubic.edges[0].is_curve = true;
            cubic.edges[0]
                .points
                .insert(1, Position { x: 10.0, y: 10.0 });
            let error = apply(&mut measured.clone(), cubic, config, true).unwrap_err();
            assert!(
                error.to_string().contains("invalid cubic controls"),
                "{error}"
            );
        });
    }

    // A cubic route keeps its controls: only its ends move onto the outlines.
    #[test]
    fn a_cubic_route_moves_only_its_ends() {
        let source = "flowchart LR\n  A((In)) --> B((Out))";
        with_measured(source, |mut measured, config| {
            let (mut layout, centers) = diagonal(&measured, |_, size| size);
            let (start, end) = (centers["A"], centers["B"]);
            let control = |x: f64, y: f64| Position { x, y };
            layout.edges[0].points = vec![
                control(start.x, start.y),
                control(start.x + 100.0, start.y),
                control(end.x - 100.0, end.y),
                control(end.x, end.y),
            ];
            layout.edges[0].is_curve = true;
            apply(&mut measured, layout, config, true).expect("applies");
            let edge = &measured.data.edges[0];
            assert!(edge.cubic_route);
            assert_eq!(edge.points.len(), 4);
            assert_eq!(edge.points[1], Point::new(start.x + 100.0, start.y));
            assert_eq!(edge.points[2], Point::new(end.x - 100.0, end.y));
            assert_ends_on_outlines(&measured, &["A", "B"]);
        });
    }

    // Every point the ELK path's intersect returns lies on the polygon the TALA path attaches to.
    #[test]
    fn outlines_hold_the_intersections_of_the_elk_path() {
        let polygon = Intersect::Polygon {
            points: vec![
                Point::new(-10.0, 0.0),
                Point::new(80.0, 0.0),
                Point::new(90.0, -40.0),
                Point::new(0.0, -40.0),
            ],
        };
        for (intersect, width, height) in [
            (Intersect::Rect, 80.0, 40.0),
            (Intersect::Circle { radius: 30.0 }, 60.0, 60.0),
            (Intersect::Ellipse { rx: 50.0, ry: 20.0 }, 100.0, 40.0),
            (polygon, 100.0, 40.0),
            (Intersect::Cylinder { rx: 40.0, ry: 8.0 }, 80.0, 70.0),
            (Intersect::TiltedCylinder { rx: 8.0, ry: 20.0 }, 120.0, 40.0),
            (
                Intersect::Captioned {
                    outline: Box::new(Intersect::Circle { radius: 18.0 }),
                    size: (36.0, 36.0),
                    caption: BBox::new(-50.0, 24.0, 100.0, 17.0),
                },
                100.0,
                82.0,
            ),
        ] {
            let center = CenterBox::new(200.0, 100.0, width, height);
            let outline = Outline::new(&intersect, width, height, Point::new(200.0, 100.0));
            for step in 0..72 {
                let angle = f64::from(step) * std::f64::consts::PI / 36.0 + 0.01;
                let (sin, cos) = ferrigura_jsmath::sin_cos(angle);
                let far = Point::new(200.0 + 500.0 * cos, 100.0 + 500.0 * sin);
                let crossing = intersect.intersect(center, far);
                let gap = outline.distance(crossing);
                assert!(gap < 0.02, "{intersect:?} at {angle}: {gap}");
            }
        }
    }

    /// The outline of a drawing without a caption.
    fn plain(drawing: &[Point]) -> Outline {
        Outline {
            drawing: drawing.to_vec(),
            caption: None,
        }
    }

    #[test]
    fn a_route_ends_where_it_first_meets_the_outline() {
        let diamond = [
            Point::new(0.0, -20.0),
            Point::new(30.0, 0.0),
            Point::new(0.0, 20.0),
            Point::new(-30.0, 0.0),
        ];
        let center = Point::new(0.0, 0.0);
        // A port on the box above the diamond's right half moves down onto its side.
        let mut points = vec![Point::new(15.0, -60.0), Point::new(15.0, -20.0)];
        attach(&mut points, &plain(&diamond), center, false);
        assert_eq!(points, [Point::new(15.0, -60.0), Point::new(15.0, -10.0)]);
        // A port beside a narrow outline continues to it towards the center.
        let dot = [
            Point::new(0.0, -2.0),
            Point::new(2.0, 0.0),
            Point::new(0.0, 2.0),
            Point::new(-2.0, 0.0),
        ];
        let mut points = vec![Point::new(10.0, -60.0), Point::new(10.0, -20.0)];
        attach(&mut points, &plain(&dot), center, false);
        assert_eq!(points.len(), 3);
        assert_eq!(points[1], Point::new(10.0, -20.0));
        assert!((points[2].x - 2.0 / 3.0).abs() < 1e-9 && (points[2].y + 4.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_route_ends_at_the_drawing_or_at_the_caption_and_never_between_them() {
        let captioned = Outline::new(
            &Intersect::Captioned {
                outline: Box::new(Intersect::Circle { radius: 18.0 }),
                size: (36.0, 36.0),
                caption: BBox::new(-50.0, 24.0, 100.0, 17.0),
            },
            100.0,
            82.0,
            Point::new(0.0, 0.0),
        );
        let end = |from: (f64, f64), port: (f64, f64)| {
            let mut points = vec![Point::new(from.0, from.1), Point::new(port.0, port.1)];
            attach(&mut points, &captioned, Point::new(0.0, 0.0), false);
            points[points.len() - 1]
        };
        // From below: at the caption's lower side.
        assert_eq!(end((0.0, 90.0), (0.0, 41.0)), Point::new(0.0, 41.0));
        assert_eq!(end((30.0, 90.0), (30.0, 41.0)), Point::new(30.0, 41.0));
        // From the side: at the drawing, or at the caption at its own height.
        assert!(end((90.0, 0.0), (50.0, 0.0)).distance(Point::new(18.0, 0.0)) < 1e-2);
        assert_eq!(end((90.0, 30.0), (50.0, 30.0)), Point::new(50.0, 30.0));
        // From above beside the drawing, and from the side below it: on to the drawing.
        for (from, port) in [
            ((-22.0, -90.0), (-22.0, -41.0)),
            ((-90.0, 21.0), (-50.0, 21.0)),
        ] {
            let end = end(from, port);
            assert!(
                (end.distance(Point::new(0.0, 0.0)) - 18.0).abs() < 0.01,
                "{from:?}: {end:?}"
            );
        }
    }

    // Several edges into one side spread over it, up to a corner the drawing cuts off and beside
    // the lines of the caption.
    #[test]
    fn elk_ends_the_edges_of_captioned_shapes_on_their_drawings_and_captions() {
        for shape in ["bpmn-start", "bpmn-gateway", "bpmn-data", "bpmn-data-store"] {
            for label in [
                "OK",
                "A long caption",
                "One line<br/>and one more<br/>below it",
            ] {
                for direction in ["TB", "BT", "LR", "RL"] {
                    let source = format!(
                        "flowchart {direction}\n  X@{{ shape: {shape}, label: \"{label}\" }}\n  \
                         A -->|A| X\n  B -->|B| X\n  C -->|C| X\n  D -->|D| X\n  E -->|E| X\n  \
                         X --> F\n  X --> G\n  X --> H"
                    );
                    with_measured(&source, |mut measured, config| {
                        crate::unified::pipeline::lay_out_for_render(&mut measured, config)
                            .expect("lays out");
                        assert_eq!(measured.data.edges.len(), 8);
                        assert_ends_on_outlines(&measured, &["X"]);
                        assert_clear_of_caption(&measured, "X", &source);
                    });
                }
            }
        }
    }

    /// Asserts that no edge runs through the caption of node `id`.
    fn assert_clear_of_caption(measured: &Measured, id: &str, source: &str) {
        let node = vertex(measured, id);
        let Intersect::Captioned { caption, .. } = &measured.shapes[id].intersect else {
            panic!("{id} has no caption");
        };
        // The edge may touch the text's box.
        let (left, right) = (caption.x + 0.05, caption.right() - 0.05);
        let (top, bottom) = (caption.y + 0.05, caption.bottom() - 0.05);
        for edge in &measured.data.edges {
            for ends in edge.points.windows(2) {
                for step in 0..=100 {
                    let at = f64::from(step) / 100.0;
                    let x = ends[0].x + (ends[1].x - ends[0].x) * at - node.x.unwrap();
                    let y = ends[0].y + (ends[1].y - ends[0].y) * at - node.y.unwrap();
                    assert!(
                        x < left || x > right || y < top || y > bottom,
                        "{} runs through the caption at {x}, {y}\n{source}",
                        edge.id
                    );
                }
            }
        }
    }

    #[test]
    fn a_route_keeps_its_end_where_no_outline_lies_ahead() {
        let square = [
            Point::new(-10.0, -10.0),
            Point::new(10.0, -10.0),
            Point::new(10.0, 10.0),
            Point::new(-10.0, 10.0),
        ];
        let center = Point::new(0.0, 0.0);
        // A route along the sides meets the side across it.
        let mut points = vec![Point::new(5.0, -60.0), Point::new(5.0, -20.0)];
        attach(&mut points, &plain(&square), center, false);
        assert_eq!(points, [Point::new(5.0, -60.0), Point::new(5.0, -10.0)]);
        // A route that meets the outline neither ahead nor on its way to a center beyond the
        // outline keeps its end.
        let beside = vec![Point::new(50.0, -60.0), Point::new(50.0, -20.0)];
        let mut points = beside.clone();
        attach(
            &mut points,
            &plain(&square),
            Point::new(100.0, 100.0),
            false,
        );
        assert_eq!(points, beside);
        // A route without a last segment keeps its end.
        let mut points = vec![Point::new(30.0, 0.0), Point::new(30.0, 0.0)];
        attach(&mut points, &plain(&square), center, false);
        assert_eq!(points, [Point::new(30.0, 0.0), Point::new(30.0, 0.0)]);
    }

    #[test]
    fn a_cubic_route_beside_an_outline_ends_on_it_towards_the_center() {
        let dot = [
            Point::new(0.0, -2.0),
            Point::new(2.0, 0.0),
            Point::new(0.0, 2.0),
            Point::new(-2.0, 0.0),
        ];
        let mut points = vec![
            Point::new(10.0, -80.0),
            Point::new(10.0, -60.0),
            Point::new(10.0, -40.0),
            Point::new(10.0, -20.0),
        ];
        attach(&mut points, &plain(&dot), Point::new(0.0, 0.0), true);
        assert_eq!(points.len(), 4);
        assert_eq!(points[2], Point::new(10.0, -40.0));
        assert!((points[3].x - 2.0 / 3.0).abs() < 1e-9 && (points[3].y + 4.0 / 3.0).abs() < 1e-9);
    }

    // TALA lays a subgraph without a direction out with none, so the adapter gives it the
    // direction of its nearest ancestor that has one, else the diagram's.
    #[test]
    fn a_subgraph_takes_the_direction_of_its_nearest_ancestor() {
        let node = |id: &str, parent: Option<&str>, dir: Option<&str>, is_group: bool| Vertex {
            id: id.to_owned(),
            parent_id: parent.map(str::to_owned),
            dir: dir.map(str::to_owned),
            is_group,
            ..Vertex::default()
        };
        let mut data = LayoutData {
            nodes: vec![
                node("outer", None, Some("LR"), true),
                node("middle", Some("outer"), None, true),
                node("inner", Some("middle"), Some(""), true),
                node("loose", None, None, true),
                node("cycle", Some("cycle"), None, true),
                node("lost", Some("gone"), None, true),
                node("leaf", Some("inner"), None, false),
                node("turned", Some("inner"), Some("BT"), false),
            ],
            direction: "TB".to_owned(),
            ..LayoutData::default()
        };
        let direction = |data: &LayoutData, id: &str| {
            let node = data.nodes.iter().find(|node| node.id == id).unwrap();
            tala_direction(data, node)
        };
        for (id, expected) in [
            ("outer", Some("LR")),
            ("middle", Some("LR")),
            ("inner", Some("LR")),
            ("loose", Some("TB")),
            ("cycle", Some("TB")),
            ("lost", Some("TB")),
            // A node keeps its own direction, or none.
            ("leaf", None),
            ("turned", Some("BT")),
        ] {
            assert_eq!(direction(&data, id).as_deref(), expected, "{id}");
        }
        data.direction = String::new();
        assert_eq!(direction(&data, "loose"), None);
        assert_eq!(direction(&data, "inner").as_deref(), Some("LR"));
    }
}
