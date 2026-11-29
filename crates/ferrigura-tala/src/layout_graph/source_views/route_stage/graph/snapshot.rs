// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline.go and internal/routing/ovg.go.

use std::{cmp::Ordering, collections::HashMap};

use serde::Serialize;

use super::super::ovg::ports::SourceOvg;
use super::{GraphArena, ViewId};
use crate::layout_graph::source_views::CloneError;
use crate::limits::Cancellation;
use crate::ovg_seed::point_key;
use crate::{Error, Point};

pub(crate) struct RoutingSnapshot {
    pub(crate) graph: GraphArena,
    pub(crate) visibility: VisibilitySnapshot,
}

#[derive(Serialize)]
pub(crate) struct VisibilitySnapshot {
    nodes: Vec<Point>,
    edges: Vec<VisibilitySnapshotEdge>,
}

#[derive(Serialize)]
struct VisibilitySnapshotEdge {
    from: Point,
    to: Point,
}

impl RoutingSnapshot {
    pub(crate) fn capture(
        arena: &GraphArena,
        root: ViewId,
        visibility: &SourceOvg,
        cancellation: Cancellation<'_>,
    ) -> Result<Self, Error> {
        let visibility = VisibilitySnapshot::capture(visibility)?;
        let graph = arena
            .clone_source_view(root, Some(cancellation))
            .map_err(CloneError::into_layout_error)?;
        Ok(Self { graph, visibility })
    }
}

impl VisibilitySnapshot {
    fn capture(visibility: &SourceOvg) -> Result<Self, Error> {
        let mut nodes: Vec<_> = visibility
            .active
            .iter()
            .map(|&vertex| visibility.vertices[vertex].point)
            .collect();
        if nodes
            .iter()
            .any(|point| !point.x.is_finite() || !point.y.is_finite())
        {
            return Err(Error::InvalidGraph);
        }
        nodes.sort_unstable_by(point_order);
        // Go's OVG pullback reconnects each link to its stored point, with
        // the last row at a repeated coordinate taking ownership.
        let positions: HashMap<_, _> = nodes
            .iter()
            .map(|&point| (point_key(point), point))
            .collect();
        let mut edges = Vec::with_capacity(visibility.edges.len());
        for edge in &visibility.edges {
            let point_at = |slot: usize| {
                let coordinate = visibility.vertices[slot].point;
                positions
                    .get(&point_key(coordinate))
                    .copied()
                    .ok_or(Error::InvalidGraph)
            };
            edges.push(VisibilitySnapshotEdge {
                from: point_at(edge.ends[0])?,
                to: point_at(edge.ends[1])?,
            });
        }
        edges.sort_unstable_by(|first, second| {
            point_order(&first.from, &second.from).then_with(|| point_order(&first.to, &second.to))
        });
        Ok(Self { nodes, edges })
    }
}

fn point_order(first: &Point, second: &Point) -> Ordering {
    let compare = |first: f64, second: f64| first.partial_cmp(&second).unwrap_or(Ordering::Equal);
    compare(first.x, second.x).then_with(|| compare(first.y, second.y))
}
