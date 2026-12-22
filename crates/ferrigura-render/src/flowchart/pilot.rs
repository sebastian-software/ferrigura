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
use crate::unified::shapes::{self, Intersect, ShapeInput, ShapeOutput};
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

/// Paints captured node boxes, routes and label centers through the normal SVG painter.
///
/// # Errors
/// Returns an error if the geometry does not cover the measured graph, or painting fails.
pub fn paint_captured(input: &Flowchart<'_, '_>, capture: Value) -> Result<String, RenderError> {
    let capture: Geometry = serde_json::from_value(capture)
        .map_err(|error| RenderError::Layout(format!("invalid pilot geometry: {error}")))?;
    let mut measured = super::measure(input)?;
    let config = Config::of(input);
    apply(&mut measured, capture, &config, true)?;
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
    let mut stadium_outlines = HashMap::new();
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
            } else {
                resize_outline(shape, &geometry)?;
                if shapes::is_stadium(node)
                    && let Intersect::Polygon { points } = &shape.intersect
                {
                    let x = geometry.x + geometry.width / 2.0;
                    let y = geometry.y + geometry.height / 2.0;
                    let outline = points
                        .iter()
                        .map(|point| Point::new(x + point.x, y + point.y))
                        .collect::<Vec<_>>();
                    stadium_outlines.insert(node.id.as_str(), outline);
                }
            }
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
        let last = edge.points.len() - 1;
        for (id, end, adjacent) in [
            (edge.start.as_str(), 0, 1),
            (edge.end.as_str(), last, last - 1),
        ] {
            if let Some(outline) = stadium_outlines.get(id) {
                edge.points[end] =
                    stadium_attachment(outline, edge.points[adjacent], edge.points[end]);
            }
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
        shape.svg,
    );
    if let (Some(offset), Some(label)) = (&mut shape.label_offset, &shape.label) {
        let center = label.bbox.center();
        offset.x = (offset.x + center.x) * scale_x + x - center.x;
        offset.y = (offset.y + center.y) * scale_y + y - center.y;
    }
    match &mut shape.intersect {
        Intersect::Polygon { points } => {
            for point in points {
                *point = Point::new(point.x * scale_x + x, point.y * scale_y + y);
            }
        }
        Intersect::Ellipse { rx, ry } => {
            *rx *= scale_x;
            *ry *= scale_y;
        }
        _ => {}
    }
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

// TALA traces an ellipse for an oval, so its port can be inside the straight-sided stadium.
// Find the first crossing on the terminal segment before the painter pulls back the arrowhead.
fn stadium_attachment(outline: &[Point], adjacent: Point, end: Point) -> Point {
    let dx = end.x - adjacent.x;
    let dy = end.y - adjacent.y;
    let length = ferrigura_jsmath::hypot(dx, dy);
    if length == 0.0 {
        return end;
    }
    // TALA rounds its traced port to whole pixels. Account for rounding just outside the outline.
    let mut nearest = 1.0 + 1.0 / length;
    let mut attachment = end;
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
        if (0.0..=1.0).contains(&along_side) && (0.0..=nearest).contains(&along_route) {
            nearest = along_route;
            attachment = Point::new(adjacent.x + along_route * dx, adjacent.y + along_route * dy);
        }
    }
    attachment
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
    apply_source(measured, layout, config, true)
}

/// [`apply_source_native`] for a layout with pinned nodes, which keeps every node where the
/// engine put it.
#[cfg(feature = "tala")]
pub(super) fn apply_source_pinned(
    measured: &mut Measured,
    layout: ferrigura_tala::source_engine::SourceLayout,
    config: &Config<'_>,
) -> Result<bool, RenderError> {
    apply_source(measured, layout, config, false)
}

#[cfg(feature = "tala")]
fn apply_source(
    measured: &mut Measured,
    layout: ferrigura_tala::source_engine::SourceLayout,
    config: &Config<'_>,
    compact: bool,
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
    let grid = apply(&mut candidate, Geometry { nodes, edges }, config, compact)?;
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
