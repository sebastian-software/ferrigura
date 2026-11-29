// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/dejitter.go.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{
    GraphArena, PlacementCandidate, PlacementTransactionOptions, ViewId,
    snapshot::{GeometryState, SnapshotError},
};
use crate::layout_graph::geometry::RouteEndpoint;
use crate::layout_graph::route_jitter::{ShiftAxis, flips, jitter, padded_shift};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::{Error, Point, geometry::Box};

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

const STAGE: &str = "DejitterTransactions";
const MAX_TRANSACTION_WORK: i64 = 1_000_000_000;

impl GraphArena {
    pub(crate) fn dejitter_source_routes(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<bool, Error> {
        let mut work = WorkGuard::new(cancellation, STAGE, MAX_TRANSACTION_WORK)
            .map_err(WorkError::into_layout_error)?;
        self.dejitter_with_work(view, cancellation, &mut work)
    }

    pub(crate) fn dejitter_source_routes_with_guard(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        work.finish().map_err(WorkError::into_layout_error)?;
        self.dejitter_with_work(view, cancellation, work)
    }

    fn dejitter_with_work(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let mut trial = self.begin_placement_transaction(
            view,
            PlacementTransactionOptions {
                affect_containers: true,
                ..PlacementTransactionOptions::default()
            },
            work,
        )?;
        let mut rollback: Option<GeometryState> = None;
        let result = catch_unwind(AssertUnwindSafe(|| -> Result<bool, Error> {
            let mut changed = false;
            let nodes = self.view(view).nodes.clone();
            for node in nodes {
                if self.skip_dejitter_node(view, node) {
                    continue;
                }
                let previous_symmetry = self
                    .source_node_symmetry(node, None, cancellation)
                    .map_err(crate::Error::from_cancellation)?;
                let incident = self.ordered_graph.nodes[node].incident_edges.clone();
                for &edge in &incident {
                    let record = &self.ordered_graph.edges[edge];
                    let reverse = record.from != node;
                    let other = if reverse { record.from } else { record.to };
                    let endpoint = RouteEndpoint { edge, reverse };
                    let Some((axis, amount)) = jitter(endpoint, self.dejitter_path(edge)) else {
                        continue;
                    };
                    if self.node_state[other].cluster.is_some()
                        || !self.can_adjust_dejitter_routes(
                            view, node, endpoint, axis, amount, &incident,
                        )?
                    {
                        continue;
                    }
                    let prior_hits = self.dejitter_crossings(view, node)?;
                    if rollback.is_none() {
                        rollback = Some(
                            GeometryState::capture(self, view, work)
                                .map_err(SnapshotError::into_layout_error)?,
                        );
                    }
                    let accepted = trial.commit(self, cancellation, work, |arena, _| {
                        let at = arena.node_state[node]
                            .top_left
                            .as_mut()
                            .ok_or(Error::InvalidGraph)?;
                        *at = axis.shifted(*at, amount);
                        let hits = arena.dejitter_crossings(view, node)?;
                        let symmetry = arena
                            .source_node_symmetry(node, None, cancellation)
                            .map_err(crate::Error::from_cancellation)?;
                        Ok(
                            if hits > prior_hits
                                || arena.dejitter_spill(node)?
                                || symmetry < previous_symmetry
                            {
                                PlacementCandidate::Rejected
                            } else {
                                PlacementCandidate::Accepted
                            },
                        )
                    })?;
                    if accepted == PlacementCandidate::Rejected {
                        continue;
                    }
                    trial.update_state(self, work)?;
                    self.apply_dejitter_routes(node, endpoint, axis, amount, &incident)?;
                    changed = true;
                }
            }
            if changed {
                work.finish().map_err(WorkError::into_layout_error)?;
            }
            Ok(changed)
        }));
        if let Some(rollback) = rollback {
            if matches!(&result, Ok(Ok(_))) {
                rollback.commit(self);
            } else {
                rollback.restore(self);
            }
        }
        match result {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn skip_dejitter_node(&self, view: ViewId, node: usize) -> bool {
        let state = &self.node_state[node];
        state.cluster.is_some()
            || state.is_container
            || self
                .node_to_tree(view)
                .is_some_and(|trees| trees.contains_key(&node))
            || state.sequence.is_some()
            || self.ordered_graph.nodes[node].fixed_top_left.is_some()
    }

    fn dejitter_path(&self, edge: usize) -> &[Point] {
        self.edge_routes
            .get(&edge)
            .map_or(&[][..], |points| points.as_slice())
    }

    fn can_adjust_dejitter_routes(
        &self,
        view: ViewId,
        node: usize,
        current: RouteEndpoint,
        axis: ShiftAxis,
        amount: f64,
        incident: &[usize],
    ) -> Result<bool, Error> {
        for &edge in incident {
            let path = self.dejitter_path(edge);
            if edge == current.edge || path.len() > 2 {
                continue;
            }
            let [first, second] = path else {
                return Err(Error::InvalidGraph);
            };
            if axis.coordinate(*first) == axis.coordinate(*second) {
                return Ok(false);
            }
        }

        let padded = padded_shift(amount);
        let mut segments = Vec::with_capacity(incident.len());
        for &edge in incident {
            let path = self.dejitter_path(edge);
            if path.len() < 2 {
                return Err(Error::InvalidGraph);
            }
            let endpoint = RouteEndpoint {
                edge,
                reverse: self.ordered_graph.edges[edge].from != node,
            };
            let [port, bend] = endpoint.nearest(path);
            if diagonal(path, port, bend) {
                continue;
            }
            let tangent = axis.is_tangent(port, bend);
            let shifted_port = axis.shifted(port, amount);
            let shifted_bend = if tangent {
                axis.shifted(bend, amount)
            } else {
                bend
            };
            let (before, pivot) = if tangent {
                (
                    bend,
                    path.get(endpoint.index(path.len(), 2))
                        .copied()
                        .ok_or(Error::InvalidGraph)?,
                )
            } else {
                (port, bend)
            };
            if (!tangent || current.edge != edge)
                && flips(axis.coordinate(before), axis.coordinate(pivot), padded)
            {
                return Ok(false);
            }
            segments.push((edge, [shifted_port, shifted_bend]));
        }

        for (edge, [first, second]) in segments {
            let edge = &self.ordered_graph.edges[edge];
            for &obstacle in &self.view(view).nodes {
                if obstacle == node
                    || self.is_descendant_of(edge.from, obstacle)
                    || self.is_descendant_of(edge.to, obstacle)
                {
                    continue;
                }
                if self.source_node_passes_through(obstacle, first, second)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn dejitter_crossings(&self, view: ViewId, node: usize) -> Result<usize, Error> {
        let mut count = 0;
        for &edge in &self.view(view).edges {
            let edge_body = &self.ordered_graph.edges[edge];
            if edge_body.from == node || edge_body.to == node {
                continue;
            }
            for points in self.dejitter_path(edge).windows(2) {
                count += usize::from(self.source_node_passes_through(node, points[0], points[1])?);
            }
        }
        Ok(count)
    }

    fn dejitter_spill(&self, node: usize) -> Result<bool, Error> {
        let Some(parent) = self.ordered_graph.nodes[node].parent else {
            return Ok(false);
        };
        let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
        let frame = self.node_box(parent)?.ok_or(Error::InvalidGraph)?;
        let inside = corners(body)
            .into_iter()
            .filter(|point| {
                frame.x <= point.x
                    && point.x <= frame.right()
                    && frame.y <= point.y
                    && point.y <= frame.bottom()
            })
            .count();
        Ok(inside != 0 && inside != 4)
    }

    fn apply_dejitter_routes(
        &mut self,
        node: usize,
        current: RouteEndpoint,
        axis: ShiftAxis,
        amount: f64,
        incident: &[usize],
    ) -> Result<(), Error> {
        for &edge in incident {
            let endpoint = RouteEndpoint {
                edge,
                reverse: self.ordered_graph.edges[edge].from != node,
            };
            let path = self.edge_routes.get_mut(&edge).ok_or(Error::InvalidGraph)?;
            let [port, bend] = endpoint.nearest(path);
            let first = endpoint.index(path.len(), 0);
            let second = endpoint.index(path.len(), 1);
            path[first] = axis.shifted(port, amount);
            if !diagonal(path, port, bend) && axis.is_tangent(port, bend) {
                path[second] = axis.shifted(bend, amount);
            }
        }
        let route = self
            .edge_routes
            .get_mut(&current.edge)
            .ok_or(Error::InvalidGraph)?;
        route.remove_range(current.bend_range(route.len()));
        Ok(())
    }
}

fn diagonal(path: &[Point], first: Point, second: Point) -> bool {
    path.len() == 2 && first.x != second.x && first.y != second.y
}

fn corners(body: Box) -> [Point; 4] {
    [
        Point {
            x: body.x,
            y: body.y,
        },
        Point {
            x: body.right(),
            y: body.y,
        },
        Point {
            x: body.right(),
            y: body.bottom(),
        },
        Point {
            x: body.x,
            y: body.bottom(),
        },
    ]
}
