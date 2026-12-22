//! Measured flowchart interchange for TALA and its development harness.

use std::collections::HashMap;
use std::time::Instant;

use ferrigura_model::flowchart::FlowchartDiagram;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::RenderError;
use crate::context::Context;
use crate::svg::number;
use crate::unified::geom::{BBox, Point};
use crate::unified::pipeline::{self, Measured};
use crate::unified::shapes::{self, Intersect, ShapeInput, ShapeOutput, TalaPorts};
use crate::unified::{Config, Section};

type Flowchart<'a, 'b> = Context<'a, FlowchartDiagram, Section<'b>>;

/// Exports the sizes and topology the two engines receive.
///
/// # Errors
/// Returns the flowchart's normal measurement errors.
pub fn measured_graph(input: &Flowchart<'_, '_>) -> Result<Value, RenderError> {
    let data = super::measure(input)?.data;
    let nodes = data.nodes.iter().map(|node| {
        let (label_width, label_height) = node.label_bbox.unwrap_or_default();
        json!({
            "id": node.id,
            "parentId": node.parent_id,
            "direction": node.dir,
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
    let mut measured = super::measure(input)?;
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
    let mut measured = super::measure(input)?;
    apply(&mut measured, capture, &Config::of(input))?;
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

/// Paints captured node boxes, routes and label centers through the normal SVG painter.
///
/// # Errors
/// Returns an error if the geometry does not cover the measured graph, or painting fails.
pub fn paint_captured(input: &Flowchart<'_, '_>, capture: Value) -> Result<String, RenderError> {
    let capture: Geometry = serde_json::from_value(capture)
        .map_err(|error| RenderError::Layout(format!("invalid pilot geometry: {error}")))?;
    let mut measured = super::measure(input)?;
    let config = Config::of(input);
    apply(&mut measured, capture, &config)?;
    super::paint_measured(input, &measured, &config, None, &|_| false)
}

/// Measures a layout call after text measurement, without serializing or painting the result.
/// The timer includes the engine adapter and application of the layout to the measured graph.
///
/// # Errors
/// Returns the flowchart's normal measurement and layout errors.
pub fn layout_time_ns(input: &Flowchart<'_, '_>, tala: bool) -> Result<u128, RenderError> {
    let mut measured = super::measure(input)?;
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

fn apply(
    measured: &mut Measured,
    capture: Geometry,
    config: &Config<'_>,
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
            if matches!(
                node.shape.as_str(),
                "squareRect" | "rect" | "rectangle" | "roundedRect"
            ) {
                let resized = shapes::draw(&ShapeInput {
                    node,
                    label: shape.label.as_ref(),
                    config,
                    dir: None,
                })?;
                let bounds = resized.bbox.browser();
                if bounds.width != geometry.width || bounds.height != geometry.height {
                    return Err(label_does_not_fit(&node.id));
                }
                *shape = resized;
            } else if !keeps_size(ports, shape) {
                resize_outline(shape, &geometry)?;
            }
        }
        if !node.is_group
            && matches!(ports, TalaPorts::Outline(_) | TalaPorts::Symbol(_))
            && let Some(shape) = measured.shapes.get(&node.id)
        {
            let (x, y) = (
                geometry.x + geometry.width / 2.0,
                geometry.y + geometry.height / 2.0,
            );
            let outline = drawn_outline(shape, Point::new(x, y));
            outlines.insert(node.id.as_str(), (outline, Point::new(x, y)));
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
    Ok(super::compact::compact(measured))
}

// TALA routes against the resized box. Map the measured outline into that box and keep
// the existing text metrics, moving only the label's center with the outline.
fn resize_outline(shape: &mut ShapeOutput, geometry: &Node) -> Result<(), RenderError> {
    let original = shape.bbox;
    if original.is_empty() || !shape.texts.is_empty() || !shape.after_label.is_empty() {
        return Err(RenderError::Layout(format!(
            "layout cannot resize the outline of node {:?}",
            geometry.id
        )));
    }
    let measured = original.browser();
    if geometry.width < measured.width || geometry.height < measured.height {
        return Err(label_does_not_fit(&geometry.id));
    }

    let scale_x = geometry.width / original.width;
    let scale_y = geometry.height / original.height;
    let center = original.center();
    let x = -center.x * scale_x;
    let y = -center.y * scale_y;
    shape.svg = format!(
        "<g transform=\"matrix({} 0 0 {} {} {})\">{}</g>",
        number(scale_x),
        number(scale_y),
        number(x),
        number(y),
        non_scaling_strokes(&shape.svg),
    );
    if let (Some(offset), Some(label)) = (&mut shape.label_offset, &shape.label) {
        let center = label.bbox.center();
        offset.x = (offset.x + center.x) * scale_x + x - center.x;
        offset.y = (offset.y + center.y) * scale_y + y - center.y;
    }
    shape.intersect = match std::mem::replace(&mut shape.intersect, Intersect::Rect) {
        Intersect::Polygon { points } => Intersect::Polygon {
            points: points
                .into_iter()
                .map(|point| Point::new(point.x * scale_x + x, point.y * scale_y + y))
                .collect(),
        },
        Intersect::Circle { radius } if scale_x == scale_y => Intersect::Circle {
            radius: radius * scale_x,
        },
        Intersect::Circle { radius: r } => Intersect::Ellipse {
            rx: r * scale_x,
            ry: r * scale_y,
        },
        Intersect::Ellipse { rx, ry } => Intersect::Ellipse {
            rx: rx * scale_x,
            ry: ry * scale_y,
        },
        Intersect::Cylinder { rx, ry } => Intersect::Cylinder {
            rx: rx * scale_x,
            ry: ry * scale_y,
        },
        Intersect::TiltedCylinder { rx, ry } => Intersect::TiltedCylinder {
            rx: rx * scale_x,
            ry: ry * scale_y,
        },
        Intersect::Rect => Intersect::Rect,
    };
    let element = shape.element;
    shape.element = BBox::new(
        element.x * scale_x + x,
        element.y * scale_y + y,
        element.width * scale_x,
        element.height * scale_y,
    );
    shape.bbox = BBox::new(
        -geometry.width / 2.0,
        -geometry.height / 2.0,
        geometry.width,
        geometry.height,
    );
    Ok(())
}

// A symbol keeps its own size at the center of TALA's box, and so does an outline with text of
// its own, such as an icon's.
fn keeps_size(ports: TalaPorts, shape: &ShapeOutput) -> bool {
    match ports {
        TalaPorts::Symbol(_) => true,
        TalaPorts::Outline(_) => {
            shape.bbox.is_empty() || !shape.texts.is_empty() || !shape.after_label.is_empty()
        }
        TalaPorts::Own => false,
    }
}

/// The outline edges meet, around the node's center, as the shape is drawn.
fn drawn_outline(shape: &ShapeOutput, center: Point) -> Vec<Point> {
    outline(&shape.intersect, shape.bbox.width, shape.bbox.height)
        .into_iter()
        .map(|point| Point::new(center.x + point.x, center.y + point.y))
        .collect()
}

// TALA places ports on the box or on its own outline for a shape. Move the end of the route
// to the first crossing of the drawn outline on the terminal segment, extended into the box when
// the port stops short of the outline, before the painter pulls back the arrowhead. When the
// extension misses the outline, the route continues from the port to the outline towards the
// center. A cubic route keeps its control points and only moves its end.
fn attach(points: &mut Vec<Point>, outline: &[Point], center: Point, is_curve: bool) {
    let last = points.len() - 1;
    let (adjacent, end) = (points[last - 1], points[last]);
    if let Some(attachment) = crossing(outline, adjacent, end) {
        points[last] = attachment;
    } else if let Some(attachment) = crossing(outline, end, center) {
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

// Keep the stroke width of a scaled outline: a scale with different factors would thicken the
// sides along the larger one.
fn non_scaling_strokes(svg: &str) -> String {
    let mut out = svg.to_owned();
    for tag in [
        "path", "polygon", "polyline", "rect", "circle", "ellipse", "line",
    ] {
        out = out.replace(
            &format!("<{tag} "),
            &format!("<{tag} vector-effect=\"non-scaling-stroke\" "),
        );
    }
    out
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
    let mut measured = super::measure(input)?;
    let config = Config::of(input);
    apply_source_native(&mut measured, layout, &config)?;
    super::paint_measured(input, &measured, &config, None, &|_| false)
}

#[cfg(feature = "tala")]
pub(super) fn apply_source_native(
    measured: &mut Measured,
    layout: ferrigura_tala::source_engine::SourceLayout,
    config: &Config<'_>,
) -> Result<bool, RenderError> {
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
    let grid = apply(&mut candidate, Geometry { nodes, edges }, config)?;
    *measured = candidate;
    Ok(grid)
}

fn missing(kind: &str, id: &str) -> RenderError {
    RenderError::Layout(format!("layout geometry is missing {kind} {id:?}"))
}

/// Returns the native routes used by the comparison page.
///
/// # Errors
/// Returns measurement or layout failures.
#[cfg(feature = "tala")]
pub fn tala_geometry(input: &Flowchart<'_, '_>) -> Result<Value, RenderError> {
    let mut measured = super::measure(input)?;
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
    let mut measured = super::measure(input)?;
    super::tala::lay_out(&mut measured, &Config::of(input))?;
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
            let outline = drawn_outline(shape, center);
            let gap = outline
                .iter()
                .zip(outline.iter().cycle().skip(1))
                .map(|(&first, &second)| segment_distance(end, first, second))
                .fold(f64::INFINITY, f64::min);
            gaps.push((edge.id.clone(), id.clone(), gap));
        }
    }
    Ok(gaps)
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
    let mut measured = super::measure(input)?;
    let config = Config::of(input);
    let graph = super::tala::graph_of(&measured);
    let layout = ferrigura_tala::layout_with_presentation(&graph)
        .map_err(|error| RenderError::Layout(error.to_string()))?;
    apply_source_native(&mut measured, layout, &config)?;
    super::paint_measured(input, &measured, &config, None, &|_| false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unified::geom::CenterBox;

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
        ] {
            let center = CenterBox::new(200.0, 100.0, width, height);
            let outline = outline(&intersect, width, height)
                .into_iter()
                .map(|point| Point::new(point.x + 200.0, point.y + 100.0))
                .collect::<Vec<_>>();
            for step in 0..72 {
                let angle = f64::from(step) * std::f64::consts::PI / 36.0 + 0.01;
                let (sin, cos) = ferrigura_jsmath::sin_cos(angle);
                let far = Point::new(200.0 + 500.0 * cos, 100.0 + 500.0 * sin);
                let crossing = intersect.intersect(center, far);
                let gap = outline
                    .iter()
                    .zip(outline.iter().cycle().skip(1))
                    .map(|(&first, &second)| segment_distance(crossing, first, second))
                    .fold(f64::INFINITY, f64::min);
                assert!(gap < 0.02, "{intersect:?} at {angle}: {gap}");
            }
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
        attach(&mut points, &diamond, center, false);
        assert_eq!(points, [Point::new(15.0, -60.0), Point::new(15.0, -10.0)]);
        // A port beside a narrow outline continues to it towards the center.
        let dot = [
            Point::new(0.0, -2.0),
            Point::new(2.0, 0.0),
            Point::new(0.0, 2.0),
            Point::new(-2.0, 0.0),
        ];
        let mut points = vec![Point::new(10.0, -60.0), Point::new(10.0, -20.0)];
        attach(&mut points, &dot, center, false);
        assert_eq!(points.len(), 3);
        assert_eq!(points[1], Point::new(10.0, -20.0));
        assert!((points[2].x - 2.0 / 3.0).abs() < 1e-9 && (points[2].y + 4.0 / 3.0).abs() < 1e-9);
    }
}
