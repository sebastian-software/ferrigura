// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/placement.go (PlaceNewEdges).

use crate::layout_graph::RoutingCluster;

use crate::compound::{EdgeCaptionSelection, PositionedEdgeCaptions, cluster_membership};

use super::{
    Box, Cancellation, ClusterCaptions, Error, Geometry, LabelWork, LayoutGraph, MAX_WORK,
    NodeObstacle, Placement, Point, RoutedLabel, guarded_shared_obstacles, order_selected,
    reserved_label_box,
};

const STAGE: &str = "PlaceNewEdgeLabels";

pub(crate) fn place_new_edges(
    graph: &LayoutGraph,
    nodes: &[Box],
    paths: &[Vec<Point>],
    clusters: &[RoutingCluster],
    captions: &EdgeCaptionSelection,
    cancellation: Cancellation<'_>,
) -> Result<PositionedEdgeCaptions, Error> {
    place_with_limit(
        graph,
        nodes,
        paths,
        clusters,
        captions,
        cancellation,
        MAX_WORK,
    )
}

fn place_with_limit(
    graph: &LayoutGraph,
    nodes: &[Box],
    paths: &[Vec<Point>],
    clusters: &[RoutingCluster],
    captions: &EdgeCaptionSelection,
    cancellation: Cancellation<'_>,
    limit: i64,
) -> Result<PositionedEdgeCaptions, Error> {
    let mut preflight = LabelWork::for_stage(cancellation, STAGE, i64::MAX)?;
    let geometry = Geometry {
        nodes,
        paths,
        shapes: None,
    };
    let eligible = validate(graph, geometry, captions, &mut preflight)?;
    let membership = cluster_membership(nodes.len(), clusters)?;
    let mut work = LabelWork::for_stage(cancellation, STAGE, limit)?;
    for _ in &captions.requested {
        work.add(1)?;
    }

    let mut edge_labels = vec![None; paths.len()];
    let mut edge_boxes = vec![None; paths.len()];
    let mut obstacles = Vec::new();
    let mut reserve =
        |index: usize, work: &mut LabelWork<'_>, obstacles: &mut Vec<Box>| -> Result<(), Error> {
            if let Some(label) = &graph.edges[index].label {
                let previous = captions.edge_locations[index].ok_or(Error::InvalidGraph)?;
                let retained = RoutedLabel {
                    anchor: previous.anchor,
                    percentage: previous.percentage,
                    width: label.width,
                    height: label.height,
                };
                let bounds = reserved_label_box(retained, &paths[index], work)?;
                edge_labels[index] = Some(retained);
                edge_boxes[index] = Some(bounds);
                obstacles.push(bounds);
            }
            Ok(())
        };
    for (index, edge) in graph.edges.iter().enumerate() {
        work.add(1)?;
        if let Some(arrowheads) = captions.arrowhead_boxes.get(index) {
            for &bounds in arrowheads.iter().flatten() {
                for _ in 0..3 {
                    work.add(paths[index].len())?;
                }
                work.finish()?;
                obstacles.push(bounds);
            }
        }
        if edge.from != edge.to && !eligible[index] {
            reserve(index, &mut work, &mut obstacles)?;
        }
    }
    for (index, edge) in graph.edges.iter().enumerate() {
        work.add(1)?;
        if edge.from == edge.to {
            reserve(index, &mut work, &mut obstacles)?;
        }
    }
    for (index, caption) in captions.node_captions.iter().enumerate() {
        work.add(1)?;
        obstacles.extend(captions.node_icons.get(index).copied().flatten());
        obstacles.extend(caption.map(|caption| caption.bounds));
    }
    let shared = guarded_shared_obstacles(paths, || work.add(1))?;
    let mut movable = Vec::new();
    for &index in &captions.requested {
        work.add(1)?;
        if eligible[index] {
            movable.push(index);
        }
    }
    let order = order_selected(paths, movable, &mut work)?;
    let outside_captions = (!clusters.is_empty()).then(|| {
        captions
            .node_captions
            .iter()
            .map(|caption| {
                caption
                    .filter(|caption| caption.outside)
                    .map(|caption| caption.bounds)
            })
            .collect::<Vec<_>>()
    });
    let clusters = outside_captions
        .as_ref()
        .map(|captions| ClusterCaptions::new(clusters, &membership, nodes, captions));
    let edge_labels_by_route = graph
        .edges
        .iter()
        .map(|edge| edge.label.as_ref())
        .collect::<Vec<_>>();
    Placement {
        paths,
        edge_labels: &edge_labels_by_route,
        previous: Some(&captions.edge_locations),
        order,
        topology: Some(graph),
        clusters,
        others: nodes
            .iter()
            .zip(&graph.nodes)
            .map(|(&body, node)| NodeObstacle {
                body,
                is_container: !node.children.is_empty(),
            })
            .collect(),
        shared,
        obstacles,
        candidates: Vec::new(),
    }
    .commit(&mut edge_labels, &mut edge_boxes, &mut work)?;
    Ok(PositionedEdgeCaptions {
        edge_labels,
        edge_boxes,
        work: work.used(),
    })
}

fn validate(
    graph: &LayoutGraph,
    geometry: Geometry<'_>,
    captions: &EdgeCaptionSelection,
    preflight: &mut LabelWork<'_>,
) -> Result<Vec<bool>, Error> {
    let edge_count = graph.edges.len();
    let node_count = graph.nodes.len();
    if geometry.nodes.len() != node_count
        || captions.node_captions.len() != node_count
        || !captions.node_icons.is_empty() && captions.node_icons.len() != node_count
        || geometry.paths.len() != edge_count
        || captions.edge_locations.len() != edge_count
        || !captions.arrowhead_boxes.is_empty() && captions.arrowhead_boxes.len() != edge_count
        || captions.requested.len() > edge_count
    {
        return Err(Error::InvalidGraph);
    }
    geometry.validate(preflight)?;
    let mut requested = vec![false; edge_count];
    for &index in &captions.requested {
        preflight.add(1)?;
        if std::mem::replace(requested.get_mut(index).ok_or(Error::InvalidGraph)?, true) {
            return Err(Error::InvalidGraph);
        }
    }
    for (index, edge) in graph.edges.iter().enumerate() {
        preflight.add(1)?;
        let location = captions.edge_locations[index];
        if let Some(value) = location
            && (edge.label.is_none() || !(0.0..=1.0).contains(&value.percentage))
        {
            return Err(Error::InvalidGraph);
        }
        requested[index] &= edge.label.is_some()
            && edge.from != edge.to
            && !location.is_some_and(|label| label.fixed);
        if edge.label.is_some() && !requested[index] && location.is_none() {
            return Err(Error::InvalidGraph);
        }
    }
    let obstacle_boxes = captions
        .node_captions
        .iter()
        .flatten()
        .map(|caption| caption.bounds)
        .chain(captions.node_icons.iter().flatten().copied())
        .chain(captions.arrowhead_boxes.iter().flatten().flatten().copied());
    for bounds in obstacle_boxes {
        preflight.add(1)?;
        if !bounds.valid() {
            return Err(Error::InvalidGraph);
        }
    }
    preflight.finish()?;
    Ok(requested)
}

#[cfg(test)]
mod tests;
