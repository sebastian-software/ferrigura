// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/coordinator.go, Crosshatch.

use crate::layout_graph::RoutingCluster;
use crate::layout_graph::{LayoutGraph, geometry::rectangle_centerline};
use crate::limits::{Cancellation, WorkError, WorkErrorKind, WorkGuard};
use crate::ovg_seed::flat_search::Rectangle;
use crate::{Error, NodeGeometry, Point, geometry::Box};

const MAX_WORK: i64 = 50_000_000;

pub(super) fn apply(
    graph: &LayoutGraph,
    nodes: &[NodeGeometry],
    paths: &mut [Vec<Point>],
    clusters: &[RoutingCluster],
) -> Result<(), Error> {
    let mut guard =
        WorkGuard::new(Cancellation::None, "Crosshatch", MAX_WORK).map_err(layout_error)?;
    crosshatch(graph, nodes, paths, clusters, &mut guard)
}

fn crosshatch(
    graph: &LayoutGraph,
    nodes: &[NodeGeometry],
    paths: &mut [Vec<Point>],
    clusters: &[RoutingCluster],
    guard: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    if clusters.is_empty() {
        return Ok(());
    }
    if graph.nodes.len() != nodes.len()
        || graph.edges.len() != paths.len()
        || nodes.iter().any(|node| {
            ![
                node.x,
                node.y,
                node.width,
                node.height,
                node.x + node.width,
                node.y + node.height,
            ]
            .into_iter()
            .all(f64::is_finite)
                || node.width < 0.0
                || node.height < 0.0
        })
    {
        return Err(Error::InvalidGraph);
    }
    let membership = super::cluster_membership(nodes.len(), clusters)?;
    for path in paths.iter() {
        for point in path {
            guard.step().map_err(layout_error)?;
            if ![point.x, point.y].into_iter().all(f64::is_finite) {
                return Err(Error::InvalidGraph);
            }
        }
        if path.len() < 2 {
            return Err(Error::InvalidGraph);
        }
    }
    let mut staged = paths.to_vec();
    for cluster in 0..clusters.len() {
        guard.step().map_err(layout_error)?;
        let mut ports = Vec::new();
        for (edge_index, edge) in graph.edges.iter().enumerate() {
            guard.step().map_err(layout_error)?;
            // Grouping only abducts external edges. Their restored endpoints
            // share the same authored edge slots after CleanupStuff.
            let from = membership[edge.from] == Some(cluster);
            let to = membership[edge.to] == Some(cluster);
            let path = &staged[edge_index];
            if from && !to {
                ports.push((path[0], edge_index));
            } else if to && !from {
                ports.push((path[path.len() - 1], edge_index));
            }
        }
        ports.sort_by(|(a, _), (b, _)| {
            a.x.partial_cmp(&b.x)
                .expect("route points are finite")
                .then_with(|| a.y.partial_cmp(&b.y).expect("route points are finite"))
        });
        for sharing in ports
            .chunk_by(|a, b| a.0 == b.0)
            .filter(|slots| slots.len() > 1)
        {
            for &(_, slot) in sharing {
                let edge = &graph.edges[slot];
                guard.step().map_err(layout_error)?;
                let [from, to] = [edge.from, edge.to];
                let bounds = |node: usize| Box {
                    x: nodes[node].x,
                    y: nodes[node].y,
                    width: nodes[node].width,
                    height: nodes[node].height,
                };
                let [start, finish] = rectangle_centerline(bounds(from), bounds(to));
                if clear_route(graph, nodes, [from, to], start, finish, guard)? {
                    guard.finish().map_err(layout_error)?;
                    staged[slot] = vec![start, finish];
                    guard.finish().map_err(layout_error)?;
                }
            }
        }
    }
    guard.finish().map_err(layout_error)?;
    paths.clone_from_slice(&staged);
    Ok(())
}

fn clear_route(
    graph: &LayoutGraph,
    nodes: &[NodeGeometry],
    owners: [usize; 2],
    start: Point,
    finish: Point,
    guard: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    for (slot, node) in nodes.iter().enumerate() {
        guard.step().map_err(layout_error)?;
        let from = descends_from(graph, owners[0], slot, guard)?;
        let to = descends_from(graph, owners[1], slot, guard)?;
        if !from && !to && Rectangle::from(node).intersects(start, finish) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn descends_from(
    graph: &LayoutGraph,
    child: usize,
    ancestor: usize,
    guard: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    let mut current = Some(child);
    while let Some(node) = current {
        guard.step().map_err(layout_error)?;
        if node == ancestor {
            return Ok(true);
        }
        current = graph.nodes[node].parent;
    }
    guard.step().map_err(layout_error)?;
    Ok(false)
}

fn layout_error(error: WorkError) -> Error {
    match error.kind {
        WorkErrorKind::Cancelled(_) => Error::Cancelled,
        _ => Error::WorkLimit,
    }
}

#[cfg(test)]
mod tests;
