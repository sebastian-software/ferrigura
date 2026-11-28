// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/quality/inspection{,_geometry,_labels}.go.

use super::labels::{covers, is_descendant, overlaps};
use super::{Box, EVALUATION_LIMIT, EvaluationError, PositionedEdge, PositionedGraph, Work};
use crate::Point;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Inspection {
    pub(crate) node_overlaps: i64,
    pub(crate) route_obstructions: i64,
    pub(crate) text_occlusions: i64,
    pub(crate) interior_crossings: i64,
    pub(crate) crossings: i64,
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

pub(crate) fn inspect_rectangular(graph: &PositionedGraph) -> Result<Inspection, EvaluationError> {
    super::validate(graph)?;
    let mut work = Work::new(None, EVALUATION_LIMIT)?;
    let mut metrics = Inspection::default();
    // Inspect also measures wire length and detour. Charge that traversal even
    // though the orientation acceptance conditions do not use either value.
    work.add(graph.nodes.len())?;
    for edge in &graph.edges {
        work.add(edge.points.len().max(1))?;
    }
    (metrics.crossings, metrics.interior_crossings) =
        super::routes::crossings(&graph.edges, &mut work)?;
    measure_geometry(graph, &mut metrics, &mut work)?;
    measure_labels(graph, &mut metrics, &mut work)?;
    work.check()?;
    Ok(metrics)
}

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

enum LabelOwner {
    Node(usize),
    Edge(usize),
}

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

fn endpoint_ancestor(
    graph: &PositionedGraph,
    edge: &PositionedEdge,
    node: usize,
    work: &mut Work<'_>,
) -> Result<bool, EvaluationError> {
    Ok(is_descendant(graph, edge.source, node, work)?
        || is_descendant(graph, edge.target, node, work)?)
}

pub(super) fn enters(bounds: Box, a: Point, b: Point) -> bool {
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
