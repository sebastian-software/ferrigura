// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/quality/inspection{,_geometry,_labels}.go.

use super::Box;
#[cfg(any(test, feature = "oracle-probes"))]
use super::labels::is_descendant;
#[cfg(any(test, feature = "oracle-probes"))]
use super::{EVALUATION_LIMIT, EvaluationError, PositionedEdge, PositionedGraph, Work};
use crate::Point;
#[cfg(any(test, feature = "oracle-probes"))]
use crate::layout_graph::geometry::{box_covers as covers, boxes_overlap as overlaps};

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Inspection {
    pub(crate) node_overlaps: i64,
    pub(crate) route_obstructions: i64,
    pub(crate) text_occlusions: i64,
    pub(crate) interior_crossings: i64,
    pub(crate) crossings: i64,
    pub(crate) detour: f64,
    pub(crate) route_length: f64,
}

impl Inspection {
    pub(crate) fn preserves(&self, before: &Self) -> bool {
        self.node_overlaps <= before.node_overlaps
            && self.route_obstructions <= before.route_obstructions
            && self.text_occlusions <= before.text_occlusions
            && self.interior_crossings <= before.interior_crossings
            && self.crossings <= before.crossings
    }
}

#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) fn inspect_rectangular(graph: &PositionedGraph) -> Result<Inspection, EvaluationError> {
    inspect(graph, None)
}

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) fn inspect(
    graph: &PositionedGraph,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Result<Inspection, EvaluationError> {
    let mut work = Work::new(cancelled, EVALUATION_LIMIT)?;
    super::validate(graph)?;
    let mut metrics = Inspection::default();
    measure_routes(graph, &mut metrics, &mut work)?;
    (metrics.crossings, metrics.interior_crossings) =
        super::routes::crossings(&graph.edges, &mut work)?;
    measure_geometry(graph, &mut metrics, &mut work)?;
    measure_labels(graph, &mut metrics, &mut work)?;
    if !metrics.route_length.is_finite() || !metrics.detour.is_finite() {
        return Err(EvaluationError::InvalidGeometry);
    }
    work.check()?;
    Ok(metrics)
}

#[cfg(any(test, feature = "oracle-probes"))]
fn measure_routes(
    graph: &PositionedGraph,
    metrics: &mut Inspection,
    work: &mut Work<'_>,
) -> Result<(), EvaluationError> {
    let mut scale = 0.0;
    let mut leaf_count = 0_u32;
    for node in &graph.nodes {
        work.step()?;
        if !node.is_container {
            scale += (node.body.width + node.body.height) / 2.0;
            leaf_count += 1;
        }
    }
    // Adding open space or expanding a container cannot lower normalized wire length.
    let scale = (scale / f64::from(leaf_count.max(1))).max(1.0);
    for edge in &graph.edges {
        work.step()?;
        let mut length = 0.0;
        for pair in edge.points.windows(2) {
            work.step()?;
            length += route_segment_length(pair[1].x - pair[0].x, pair[1].y - pair[0].y);
        }
        metrics.route_length += length / scale;
        if edge.source != edge.target
            && let [first, .., last] = edge.points.as_slice()
        {
            let direct = (last.x - first.x).abs() + (last.y - first.y).abs();
            metrics.detour += (length - direct).max(0.0) / scale.max(direct);
        }
    }
    Ok(())
}

#[cfg(any(test, feature = "oracle-probes"))]
fn route_segment_length(dx: f64, dy: f64) -> f64 {
    let (large, small) = (dx.abs().max(dy.abs()), dx.abs().min(dy.abs()));
    if large == 0.0 || large.is_infinite() {
        return large;
    }
    // D2 uses Go's scaled Hypot. Keep its arithmetic order for diagonal segments.
    let ratio = small / large;
    large * (1.0 + ratio * ratio).sqrt()
}

#[cfg(any(test, feature = "oracle-probes"))]
fn measure_geometry(
    graph: &PositionedGraph,
    metrics: &mut Inspection,
    work: &mut Work<'_>,
) -> Result<(), EvaluationError> {
    for (index, node) in graph.nodes.iter().enumerate() {
        work.step()?;
        for (other_index, other) in graph.nodes.iter().enumerate().skip(index + 1) {
            work.step()?;
            if overlaps(node.body, other.body, 0.0)
                && !is_descendant(graph, index, other_index, work)?
                && !is_descendant(graph, other_index, index, work)?
            {
                metrics.node_overlaps += 1;
            }
        }
        for edge in &graph.edges {
            work.step()?;
            if endpoint_ancestor(graph, edge, index, work)?
                && index != edge.source
                && index != edge.target
            {
                continue;
            }
            for (segment, pair) in edge.points.windows(2).enumerate() {
                work.step()?;
                if (segment == 0 && edge.source == index)
                    || (segment + 2 == edge.points.len() && edge.target == index)
                {
                    continue;
                }
                if enters(node.body, pair[0], pair[1]) {
                    metrics.route_obstructions += 1;
                    break;
                }
            }
        }
    }
    Ok(())
}

#[cfg(any(test, feature = "oracle-probes"))]
enum LabelOwner {
    Node(usize),
    Edge(usize),
}

#[cfg(any(test, feature = "oracle-probes"))]
fn measure_labels(
    graph: &PositionedGraph,
    metrics: &mut Inspection,
    work: &mut Work<'_>,
) -> Result<(), EvaluationError> {
    work.step()?;
    let mut labels = Vec::new();
    for (index, node) in graph.nodes.iter().enumerate() {
        work.step()?;
        for bounds in [node.label, node.icon].into_iter().flatten() {
            if node.outside_label {
                work.add(4 * graph.nodes.len())?;
            }
            if bounds.width > 0.0 && bounds.height > 0.0 {
                labels.push((LabelOwner::Node(index), bounds));
            }
        }
    }
    for (index, edge) in graph.edges.iter().enumerate() {
        work.step()?;
        if edge.points.len() < 2 {
            continue;
        }
        for bounds in [
            edge.label.filter(|_| edge.label_is_positioned),
            edge.source_arrowhead_label,
            edge.target_arrowhead_label,
        ]
        .into_iter()
        .flatten()
        {
            work.add(edge.points.len())?;
            if bounds.width > 0.0 && bounds.height > 0.0 {
                labels.push((LabelOwner::Edge(index), bounds));
            }
        }
    }
    for (index, (owner, label)) in labels.iter().enumerate() {
        work.step()?;
        for (_, other) in &labels[..index] {
            work.step()?;
            metrics.text_occlusions += i64::from(overlaps(*label, *other, 0.0));
        }
        for (node_index, node) in graph.nodes.iter().enumerate() {
            work.step()?;
            if !overlaps(*label, node.body, 0.0) {
                continue;
            }
            let ancestor = match *owner {
                LabelOwner::Node(owner) => is_descendant(graph, owner, node_index, work)?,
                LabelOwner::Edge(owner) => {
                    let edge = &graph.edges[owner];
                    endpoint_ancestor(graph, edge, node_index, work)?
                        && node_index != edge.source
                        && node_index != edge.target
                }
            };
            if !ancestor || !covers(node.body, *label) {
                metrics.text_occlusions += 1;
            }
        }
        for (edge, item) in graph.edges.iter().enumerate() {
            work.step()?;
            if matches!(*owner, LabelOwner::Edge(index) if index == edge) {
                continue;
            }
            for pair in item.points.windows(2) {
                work.step()?;
                if enters(*label, pair[0], pair[1]) {
                    metrics.text_occlusions += 1;
                    break;
                }
            }
        }
    }
    Ok(())
}

#[cfg(any(test, feature = "oracle-probes"))]
fn endpoint_ancestor(
    graph: &PositionedGraph,
    edge: &PositionedEdge,
    node: usize,
    work: &mut Work<'_>,
) -> Result<bool, EvaluationError> {
    Ok(is_descendant(graph, edge.source, node, work)?
        || is_descendant(graph, edge.target, node, work)?)
}

pub(crate) fn enters(bounds: Box, a: Point, b: Point) -> bool {
    if bounds.width <= 0.0 || bounds.height <= 0.0 || a == b {
        return false;
    }
    let (mut low, mut high) = (0.0_f64, 1.0_f64);
    for [start, delta, minimum, maximum] in [
        [a.x, b.x - a.x, bounds.x, bounds.right()],
        [a.y, b.y - a.y, bounds.y, bounds.bottom()],
    ] {
        if delta == 0.0 {
            if start <= minimum || start >= maximum {
                return false;
            }
            continue;
        }
        let mut first = (minimum - start) / delta;
        let mut last = (maximum - start) / delta;
        if first > last {
            std::mem::swap(&mut first, &mut last);
        }
        low = low.max(first);
        high = high.min(last);
        if low >= high {
            return false;
        }
    }
    low < high
}
