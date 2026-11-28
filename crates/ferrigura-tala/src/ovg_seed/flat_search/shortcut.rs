// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/shortcut_routes.go.

use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::quality::EVALUATION_LIMIT;
use crate::{Error, NodeGeometry, Point};

use super::nudge_channels::safety::{RouteObstacles, same_direction};
use super::work::{GuardedScan, RouteScan};
use super::{OrdinaryEdge, PositionedText, TextOwner};

pub(super) mod geometry;
use geometry::candidate_safe;

pub(super) const INPUT_LIMIT: usize = 256;
const MAX_ROUTE: usize = 32;
pub(super) const EPSILON: f64 = 1e-6;
pub(super) const SPACING: f64 = 40.0;
const INSPECTION_LIMIT: i64 = EVALUATION_LIMIT as i64;

/// Reduces bends while retaining the ports, their approaches, and other
/// geometry of a positioned, flat rectangular drawing with a closed edge inventory.
/// Each `labeled_edges` entry marks an edge carrying any authored label.
/// `texts` contains boxes at their retained position on the current paths.
/// Oversized inputs and shortcut search exhaustion leave routes unchanged.
/// # Errors
/// Returns invalid graph if the node, edge, or label inputs do not describe the
/// supplied drawing or work limit if an independent quality inspection exhausts
/// its budget. Successful mutations publish atomically.
pub fn shortcut_edge_routes(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    labeled_edges: &[bool],
    texts: &[PositionedText],
    work: &mut usize,
) -> Result<(), Error> {
    shortcut_edge_routes_with_obstacles(
        RouteObstacles::flat(nodes, edges),
        paths,
        labeled_edges,
        texts,
        ShortcutInventory::default(),
        work,
    )
}

/// Metadata of the positioned graph. Empty flag tables represent a graph
/// without curves or nodes indexed in the tree workspace.
#[derive(Clone, Copy, Default)]
pub struct ShortcutInventory<'a> {
    pub node_edges: Option<&'a [Vec<usize>]>,
    pub curved_edges: &'a [bool],
    pub tree_nodes: &'a [bool],
}

/// Positioned route inventory for the cancellable shortcut pass. Any text
/// owned by an edge locks that route, including endpoint captions. A supplied
/// incidence table can record routes outside the active inventory.
pub struct ShortcutRoutes<'a> {
    pub nodes: &'a [NodeGeometry],
    pub edges: &'a [OrdinaryEdge],
    pub labeled_edges: &'a [bool],
    pub texts: &'a [PositionedText],
    pub inventory: ShortcutInventory<'a>,
}

/// Runs the native shortcut pass with cooperative cancellation.
///
/// # Errors
/// Rejects invalid inventory, cancellation, and quality inspection exhaustion
/// before publishing routes.
pub fn shortcut_edge_routes_with_cancellation(
    inputs: ShortcutRoutes<'_>,
    paths: &mut [Vec<Point>],
    remaining: &mut usize,
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    let mut work = GuardedScan::new(remaining, cancellation);
    optional_stage(shortcut_stage(
        RouteObstacles::flat(inputs.nodes, inputs.edges),
        paths,
        inputs.labeled_edges,
        inputs.texts,
        inputs.inventory,
        INSPECTION_LIMIT,
        &mut work,
    ))
}

pub(crate) fn shortcut_edge_routes_with_obstacles(
    obstacles: RouteObstacles<'_>,
    paths: &mut [Vec<Point>],
    labeled_edges: &[bool],
    texts: &[PositionedText],
    inventory: ShortcutInventory<'_>,
    remaining: &mut usize,
) -> Result<(), Error> {
    let mut work = GuardedScan::new(remaining, Cancellation::None);
    optional_stage(shortcut_stage(
        obstacles,
        paths,
        labeled_edges,
        texts,
        inventory,
        INSPECTION_LIMIT,
        &mut work,
    ))
}

#[derive(Debug, PartialEq, Eq)]
enum ShortcutFailure {
    Routing(Error),
    Inspection(Error),
}

impl From<Error> for ShortcutFailure {
    fn from(error: Error) -> Self {
        Self::Routing(error)
    }
}

fn optional_stage(result: Result<(), ShortcutFailure>) -> Result<(), Error> {
    match result {
        Ok(()) | Err(ShortcutFailure::Routing(Error::WorkLimit)) => Ok(()),
        Err(ShortcutFailure::Routing(error) | ShortcutFailure::Inspection(error)) => Err(error),
    }
}

fn shortcut_stage(
    obstacles: RouteObstacles<'_>,
    paths: &mut [Vec<Point>],
    labeled_edges: &[bool],
    texts: &[PositionedText],
    inventory: ShortcutInventory<'_>,
    inspection_limit: i64,
    work: &mut GuardedScan<'_, '_>,
) -> Result<(), ShortcutFailure> {
    work.check()?;
    let RouteObstacles { nodes, edges, .. } = obstacles;
    if nodes.len() > INPUT_LIMIT
        || edges.len() > INPUT_LIMIT
        || paths.len() > INPUT_LIMIT
        || paths
            .iter()
            .try_fold(INPUT_LIMIT, |points, path| points.checked_sub(path.len()))
            .is_none()
    {
        work.check()?;
        return Ok(());
    }
    if !obstacles.has_valid_inventory()
        || inventory
            .node_edges
            .is_some_and(|incidence| incidence.len() != nodes.len())
        || !inventory.curved_edges.is_empty() && inventory.curved_edges.len() != edges.len()
        || !inventory.tree_nodes.is_empty() && inventory.tree_nodes.len() != nodes.len()
        || edges.len() != paths.len()
        || edges.len() != labeled_edges.len()
        || edges
            .iter()
            .flat_map(|edge| edge.owners)
            .any(|owner| owner >= nodes.len())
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
        })
        || paths
            .iter()
            .flatten()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
    {
        return Err(Error::InvalidGraph.into());
    }

    let mut locks = [false; INPUT_LIMIT];
    for text in texts {
        match text.owner {
            TextOwner::Node(node) if node >= nodes.len() => return Err(Error::InvalidGraph.into()),
            TextOwner::Edge(edge) if edge >= edges.len() => return Err(Error::InvalidGraph.into()),
            TextOwner::Edge(edge) => locks[edge] = true,
            TextOwner::Node(_) => {}
        }
    }
    let mut staged = paths.to_vec();
    let mut labels_ready = false;
    let mut inventory_checked = false;
    for (edge, data) in edges.iter().enumerate() {
        work.step()?;
        let before = &staged[edge];
        if data.invisible
            || inventory.curved_edges.get(edge).copied().unwrap_or(false)
            || data
                .owners
                .iter()
                .any(|&node| inventory.tree_nodes.get(node).copied().unwrap_or(false))
            || data.owners[0] == data.owners[1]
            || labeled_edges[edge]
            || locks[edge]
            || !(5..=MAX_ROUTE).contains(&before.len())
            || !orthogonal(before)
        {
            continue;
        }
        let mut unsupported = false;
        for (index, route) in staged.iter().enumerate() {
            work.step()?;
            unsupported = unsupported
                || inventory.curved_edges.get(index).copied().unwrap_or(false)
                || !orthogonal(route);
        }
        if unsupported {
            work.check()?;
            return Ok(());
        }
        if !labels_ready {
            for _ in nodes {
                work.add(1 + 4 * nodes.len())?;
            }
            for path in &staged {
                work.add(1 + 3 * path.len())?;
            }
            labels_ready = true;
        }
        let Some(best) = best_shortcut(obstacles, edge, &staged, texts, work)? else {
            continue;
        };
        if !inventory_checked {
            if let Some(incidence) = inventory.node_edges {
                for node in incidence {
                    for &incident in node {
                        work.step()?;
                        if incident >= edges.len() {
                            work.check()?;
                            return Ok(());
                        }
                    }
                }
            }
            inventory_checked = true;
        }
        let (before_metrics, before_occlusions) =
            inspect(obstacles, &staged, texts, inspection_limit, work)
                .map_err(ShortcutFailure::Inspection)?;
        let original = std::mem::replace(&mut staged[edge], best);
        let (after_metrics, after_occlusions) =
            inspect(obstacles, &staged, texts, inspection_limit, work)
                .map_err(ShortcutFailure::Inspection)?;
        if after_metrics.obstructions > before_metrics.obstructions
            || after_metrics.crossings > before_metrics.crossings
            || after_occlusions > before_occlusions
            || after_metrics.length > before_metrics.length + EPSILON
        {
            staged[edge] = original;
        }
    }
    work.check()?;
    paths.clone_from_slice(&staged);
    Ok(())
}

fn inspect(
    obstacles: RouteObstacles<'_>,
    paths: &[Vec<Point>],
    texts: &[PositionedText],
    limit: i64,
    stage: &GuardedScan<'_, '_>,
) -> Result<(super::nudge_channels::safety::Metrics, usize), Error> {
    let mut inspection = WorkGuard::new(stage.cancellation(), "Inspect", limit)
        .map_err(WorkError::into_layout_error)?;
    let metrics = obstacles.inspect(paths, &mut inspection)?;
    let occlusions = obstacles.count_text_occlusions(paths, texts, &mut inspection)?;
    inspection.finish().map_err(WorkError::into_layout_error)?;
    Ok((metrics, occlusions))
}

fn best_shortcut(
    obstacles: RouteObstacles<'_>,
    edge: usize,
    paths: &[Vec<Point>],
    texts: &[PositionedText],
    work: &mut impl RouteScan,
) -> Result<Option<Vec<Point>>, Error> {
    let before = &paths[edge];
    let original_bends = bends(before);
    let original_length = length(before);
    let mut best = None;
    let mut best_bends = original_bends;
    let mut best_length = original_length;
    for start in 0..before.len() - 3 {
        for end in start + 3..before.len() {
            for horizontal in [true, false] {
                work.add(before.len())?;
                let candidate = candidate(before, start, end, horizontal);
                let candidate_length = length(&candidate);
                let candidate_bends = bends(&candidate);
                if candidate_bends >= original_bends
                    || candidate_bends > best_bends
                    || candidate_length > original_length + EPSILON
                    || (candidate_bends == best_bends && candidate_length >= best_length - EPSILON)
                    || !orthogonal(&candidate)
                {
                    continue;
                }
                if candidate_safe(obstacles, edge, paths, &candidate, texts, true, work)? {
                    best = Some(candidate);
                    best_bends = candidate_bends;
                    best_length = candidate_length;
                }
            }
        }
    }
    Ok(best)
}

pub(super) fn orthogonal(points: &[Point]) -> bool {
    points.len() >= 2
        && points
            .windows(2)
            .all(|pair| pair[0] != pair[1] && (pair[0].x == pair[1].x || pair[0].y == pair[1].y))
        && points.windows(3).all(|p| {
            (p[0].x != p[2].x && p[0].y != p[2].y) || same_direction(p[0], p[1], p[1], p[2])
        })
}

pub(super) fn length(points: &[Point]) -> f64 {
    points
        .windows(2)
        .map(|p| (p[1].x - p[0].x).abs() + (p[1].y - p[0].y).abs())
        .sum()
}

pub(super) fn bends(points: &[Point]) -> usize {
    points
        .windows(3)
        .filter(|p| (p[1].x - p[0].x) * (p[2].y - p[1].y) != (p[1].y - p[0].y) * (p[2].x - p[1].x))
        .count()
}

fn candidate(points: &[Point], start: usize, end: usize, horizontal: bool) -> Vec<Point> {
    let elbow = if horizontal {
        Point {
            x: points[end].x,
            y: points[start].y,
        }
    } else {
        Point {
            x: points[start].x,
            y: points[end].y,
        }
    };
    let mut output = Vec::with_capacity(points.len());
    for &point in points[..=start]
        .iter()
        .chain(std::iter::once(&elbow))
        .chain(&points[end..])
    {
        if output.last() == Some(&point) {
            continue;
        }
        while let [.., a, b] = output.as_slice() {
            if !same_direction(*a, *b, *b, point) {
                break;
            }
            output.pop();
        }
        output.push(point);
    }
    output
}

#[cfg(test)]
mod tests;
