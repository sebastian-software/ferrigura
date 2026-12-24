//! The paint of a laid-out mindmap: the node groups, the edge paths with their labels, and the markers
//! (`insertMarkers` in `cose-bilkent/render.ts` 41-49, `insertNode` 70-73, `insertEdge` 159-167 and
//! `insertEdgeLabel` 143). The DOM order is the reference's: markers, the empty subgraph group, the
//! edge paths, the edge labels, and then the nodes, which paint over the edges.
//!
//! Native routes paint as tapered stems and cubic connectors. Other layouts keep the reference's
//! `basis` through the points after `fixCorners` (`edges.js` 729-738), with no clipping. See
//! `docs/diagrams/mindmap.md#layout-and-rendering` for the reference's path attributes.

use std::fmt::Write as _;

use crate::svg::{escape, push_number};
use crate::unified::data::{Edge, LayoutData};
use crate::unified::edges;
use crate::unified::geom::{BBox, Point};
use crate::unified::markers;
use crate::unified::path::{Curve, curve_path, fix_corners, path_bounds, path_length};
use crate::unified::pipeline::{Measured, cover};
use crate::unified::shapes::{LinkForm, node_svg};

/// What the mindmap paints: the root group's content, and the box the drawing covers.
#[derive(Debug)]
pub struct Painted {
    /// The markers, then the groups `g.subgraphs`, `g.edgePaths`, `g.edgeLabels` and `g.nodes`, as the
    /// root group's children.
    pub root: String,
    /// The box the painted elements cover: what `getBBox` of the svg gives, before the padding.
    pub bounds: Option<BBox>,
}

/// Paints the measured and laid-out diagram. `id` is the diagram's id, which prefixes every DOM id.
pub fn paint(
    measured: &Measured,
    id: &str,
    animation: Option<crate::animation::Animation>,
) -> Result<Painted, crate::RenderError> {
    let data: &LayoutData = &measured.data;
    let root = data.nodes.first().map(|node| node.id.as_str());
    let paths: Vec<_> = data
        .edges
        .iter()
        .map(|edge| route_path(edge, root == Some(edge.start.as_str())))
        .collect();
    let mut animator = animation
        .map(|options| {
            let lengths = paths
                .iter()
                .map(|path| path_length(path.reveal()))
                .collect();
            crate::animation::Animator::from_lengths(id, &data.nodes, &data.edges, lengths, options)
        })
        .transpose()?;
    let mut bounds: Option<BBox> = None;

    let mut nodes = String::new();
    for (index, node) in data.nodes.iter().enumerate() {
        let Some(shape) = measured.shapes.get(&node.id) else {
            continue;
        };
        let (x, y) = (node.x.unwrap_or(0.0), node.y.unwrap_or(0.0));
        cover(&mut bounds, shape.bbox.translate(x, y));
        let svg = node_svg(node, shape, id, LinkForm::Flowchart);
        match &mut animator {
            Some(animator) => nodes.push_str(&animator.node(index, &svg)),
            None => nodes.push_str(&svg),
        }
    }

    let mut edge_paths = String::new();
    let mut edge_labels = String::new();
    let escaped_id = escape(id);
    for (index, (edge, path)) in data.edges.iter().zip(&paths).enumerate() {
        if edge.points.is_empty() {
            continue;
        }
        if let Some(bbox) = path_bounds(&path.d) {
            cover(&mut bounds, bbox);
        }
        let edge_id = escape(&edge.id);
        match &mut animator {
            Some(animator) => {
                let mut svg = String::new();
                write_edge_path(&mut svg, edge, path, &escaped_id, &edge_id);
                edge_paths.push_str(&animator.edge(index, &svg, path.reveal()));
            }
            None => write_edge_path(&mut edge_paths, edge, path, &escaped_id, &edge_id),
        }
        write_empty_edge_label(&mut edge_labels, &edge_id);
    }

    let animation = animator
        .map(crate::animation::Animator::finish)
        .unwrap_or_default();
    let root = format!(
        "{markers}<g class=\"subgraphs\"></g><g class=\"edgePaths\">{edge_paths}</g><g class=\"edgeLabels\">{edge_labels}</g><g class=\"nodes\">{nodes}</g>{animation}",
        markers = markers::point_markers(id, super::data::DIAGRAM_TYPE),
    );
    Ok(Painted { root, bounds })
}

/// The path as drawn, with a separate centerline for revealing a filled stem.
struct Route {
    d: String,
    centerline: Option<String>,
    class: &'static str,
}

impl Route {
    fn reveal(&self) -> &str {
        self.centerline.as_deref().unwrap_or(&self.d)
    }
}

fn route_path(edge: &Edge, first_level: bool) -> Route {
    if edge.cubic_route
        && let Ok(points) = <[Point; 4]>::try_from(edge.points.as_slice())
    {
        let mut centerline = String::new();
        write_cubic(&mut centerline, points);
        return if first_level {
            Route {
                d: stem_path(points),
                centerline: Some(centerline),
                class: " mindmap-stem",
            }
        } else {
            Route {
                d: centerline,
                centerline: None,
                class: " mindmap-connector",
            }
        };
    }

    Route {
        d: curve_path(Curve::Basis, &fix_corners(&edge.points)).unwrap_or_default(),
        centerline: None,
        class: "",
    }
}

/// Appends the cubic curve through its four control points, after `M`.
fn write_cubic(out: &mut String, [start, first, second, end]: [Point; 4]) {
    out.push('M');
    write_coordinates(out, start);
    write_curve(out, first, second, end);
}

fn write_curve(out: &mut String, first: Point, second: Point, end: Point) {
    out.push('C');
    write_coordinates(out, first);
    out.push(' ');
    write_coordinates(out, second);
    out.push(' ');
    write_coordinates(out, end);
}

fn write_coordinates(out: &mut String, point: Point) {
    push_number(out, point.x);
    out.push(',');
    push_number(out, point.y);
}

/// Offsets both sides of the common centerline, reducing the stem from 9.6 to 3.2 pixels.
fn stem_path(points: [Point; 4]) -> String {
    let offsets = [4.8, 4.8, 1.6, 1.6];
    let side =
        |sign| std::array::from_fn(|i| Point::new(points[i].x, points[i].y + sign * offsets[i]));
    let mut path = String::new();
    write_cubic(&mut path, side(-1.0));
    let [start, first, second, end] = side(1.0);
    path.push('L');
    write_coordinates(&mut path, end);
    write_curve(&mut path, second, first, start);
    path.push('Z');
    path
}

/// The `path` of an edge (`insertEdge`, `edges.js` 857-901): its id is the diagram's id and the edge's,
/// its classes are the thickness and the pattern before the edge's own, and `style` is the reference's
/// `undefined;;;undefined`, since an edge of the mindmap has no `style`. The two ids are escaped.
fn write_edge_path(out: &mut String, edge: &Edge, path: &Route, id: &str, edge_id: &str) {
    let encoded = edges::data_points(&edge.points);
    let _ = write!(
        out,
        "<path d=\"{d}\" id=\"{id}-{edge_id}\" class=\" edge-thickness-{thickness} edge-pattern-solid {classes}{route_class}\" style=\"undefined;;;undefined\" data-edge=\"true\" data-et=\"edge\" data-id=\"{edge_id}\" data-look=\"{look}\" data-points=\"{encoded}\"></path>",
        d = path.d,
        thickness = escape(&edge.thickness),
        classes = escape(&edge.classes),
        route_class = path.class,
        look = escape(&edge.look),
    );
}

/// The label of an edge with no text (`insertEdgeLabel`, `edges.js` 84-101 and 119-126): its group,
/// with an empty `text` and `tspan`, and the background rectangle the reference leaves beside it.
/// The edge's id is escaped.
fn write_empty_edge_label(out: &mut String, edge_id: &str) {
    let _ = write!(
        out,
        "<g class=\"edgeLabel\"><g class=\"label\" data-id=\"{edge_id}\" transform=\"translate(0, 0)\"><text y=\"-10.1\" text-anchor=\"middle\"><tspan class=\"text-outer-tspan row\" x=\"0\" y=\"-0.1em\" dy=\"1.1em\" text-anchor=\"middle\"></tspan></text></g></g><g><rect class=\"background\" style=\"stroke: none\"></rect></g>",
    );
}
