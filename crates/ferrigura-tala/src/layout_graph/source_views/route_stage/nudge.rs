// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/nudge_channels.go.

use super::{
    Error, GraphArena, MAX_ROUTE_STAGE_WORK, SourceRouteGuard, ViewId,
    mutation::{PendingRouteStage, RouteMutations},
};
use crate::limits::Cancellation;
use crate::{NodeGeometry, Point, quality::EVALUATION_LIMIT};
use crate::{
    node_shape::D2ShapeKind,
    ovg_seed::{
        RouteScan,
        flat_search::{ChannelEdge, SourceChannelAxis},
    },
};

#[cfg(test)]
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(test)]
mod tests;

const STAGE: &str = "NudgeChannels";
const MAX_CHANNEL_SEGMENTS: usize = 256;
const EPSILON: f64 = 1e-6;

impl RouteScan for SourceRouteGuard<'_> {
    fn add(&mut self, amount: usize) -> Result<(), Error> {
        Self::add(self, amount as u64)
    }

    fn check(&self) -> Result<(), Error> {
        self.finish()
    }
}

impl GraphArena {
    pub(crate) fn source_nudge_edge_channels(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.source_nudge_channels_observed(view, cancellation, MAX_ROUTE_STAGE_WORK, true, |_| {})
    }

    fn source_nudge_channels_observed(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        limit: u64,
        optional: bool,
        observe: impl FnOnce(u64),
    ) -> Result<(), Error> {
        check_cancel(cancellation)?;
        if self.nudge_input_too_large(view) {
            return check_cancel(cancellation);
        }
        self.validate_source_view(view, cancellation, STAGE)
            .map_err(super::super::preflight::PreflightError::into_layout_error)?;
        let mut guard = SourceRouteGuard::new(cancellation, limit)?;
        let result = (|| {
            self.validate_source_route_geometry(view, &[], &mut guard)?;
            self.source_route_transaction(view, &[], &mut guard, |arena, guard| {
                arena.nudge_live_channels(view, guard, &|arena| {
                    arena.source_inspect(view, cancellation, EVALUATION_LIMIT as i64, |_| {})
                })
            })
        })();
        observe(guard.used());
        if optional && guard.limit_refused() && result == Err(Error::WorkLimit) {
            return Ok(());
        }
        result
    }

    fn nudge_input_too_large(&self, view: ViewId) -> bool {
        let graph = self.view(view);
        if graph.nodes.len() > MAX_CHANNEL_SEGMENTS || graph.edges.len() > MAX_CHANNEL_SEGMENTS {
            return true;
        }
        let mut remaining = MAX_CHANNEL_SEGMENTS;
        for &edge in &graph.edges {
            let points = self.edge_routes.get(&edge).map_or(0, |points| points.len());
            let Some(available) = remaining.checked_sub(points) else {
                return true;
            };
            remaining = available;
        }
        false
    }

    fn nudge_live_channels(
        &mut self,
        view: ViewId,
        guard: &mut SourceRouteGuard<'_>,
        inspect: &impl Fn(&Self) -> Result<crate::quality::inspection::Inspection, Error>,
    ) -> Result<(), Error> {
        for horizontal in [true, false] {
            let scope = NudgeScope::capture(self, view)?;
            let mut routes = scope.clone_routes(self);
            let axis = SourceChannelAxis::build(
                &scope.nodes,
                &scope.metadata,
                &routes,
                horizontal,
                guard,
            )?;
            if axis.is_empty() {
                continue;
            }
            let snapshot = RouteMutations::capture(self, view, &[], guard)?;
            let closed = snapshot.channel_inventory_is_closed(self, guard)?;
            let mut pending = PendingRouteStage::new(self, snapshot);
            if !closed {
                return Ok(());
            }
            let before_routes = scope.copy_routes(pending.arena(), guard)?;
            let before = inspect(pending.arena())?;
            let curves: Vec<_> = scope.metadata.iter().map(|edge| edge.curve).collect();
            let arena = &*pending.arena();
            let changed = axis.apply(
                &mut routes,
                &curves,
                |edge, a, b, work| arena.simplify_hits_nodes(view, scope.edges[edge], a, b, work),
                guard,
            )?;
            if !changed {
                pending.commit();
                continue;
            }

            let arena = pending.arena();
            for (&slot, points) in scope.edges.iter().zip(&routes) {
                if let Some(old) = arena.edge_routes.get_mut(&slot) {
                    old.copy_from_slice(points);
                }
            }
            let after = inspect(arena)?;
            if after.route_obstructions > before.route_obstructions
                || after.crossings > before.crossings
                || after.text_occlusions > before.text_occlusions
                || after.route_length > before.route_length + EPSILON
            {
                continue;
            }
            for ((&slot, points), original) in scope.edges.iter().zip(&routes).zip(&before_routes) {
                if points != original {
                    let deduplicated = remove_duplicate_points(points, guard)?;
                    arena.edge_routes.insert(slot, deduplicated);
                }
            }
            pending.commit();
        }
        Ok(())
    }
}

struct NudgeScope {
    nodes: Vec<NodeGeometry>,
    edges: Vec<usize>,
    metadata: Vec<ChannelEdge>,
}

impl NudgeScope {
    fn capture(arena: &GraphArena, view: ViewId) -> Result<Self, Error> {
        let graph = arena.view(view);
        let nodes = graph
            .nodes
            .iter()
            .map(|&slot| {
                let body = arena.node_box(slot)?.ok_or(Error::InvalidGraph)?;
                Ok(NodeGeometry {
                    x: body.x,
                    y: body.y,
                    width: body.width,
                    height: body.height,
                    id: arena.ordered_graph.nodes[slot].absolute_id.clone(),
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let metadata = graph
            .edges
            .iter()
            .map(|&slot| {
                let edge = &arena.ordered_graph.edges[slot];
                let endpoints = [edge.from, edge.to];
                ChannelEdge {
                    fixed_port: endpoints
                        .iter()
                        .any(|&node| arena.source_shape_kind(node) == D2ShapeKind::Diamond)
                        || arena
                            .edge_columns
                            .get(&slot)
                            .is_some_and(|columns| columns.iter().any(Option::is_some)),
                    curve: edge.is_curve,
                    loop_edge: edge.from == edge.to,
                    tree_endpoint: endpoints.iter().any(|node| {
                        arena
                            .node_to_tree(view)
                            .is_some_and(|trees| trees.contains_key(node))
                    }),
                }
            })
            .collect();
        Ok(Self {
            nodes,
            edges: graph.edges.clone(),
            metadata,
        })
    }

    fn clone_routes(&self, arena: &GraphArena) -> Vec<Vec<Point>> {
        self.edges
            .iter()
            .map(|&edge| self.route(arena, edge).to_vec())
            .collect()
    }

    fn copy_routes(
        &self,
        arena: &GraphArena,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<Vec<Vec<Point>>, Error> {
        self.edges
            .iter()
            .map(|&edge| {
                let route = self.route(arena, edge);
                guard.add(route.len() as u64 + 1)?;
                Ok(route.to_vec())
            })
            .collect()
    }

    fn route<'a>(&self, arena: &'a GraphArena, edge: usize) -> &'a [Point] {
        arena
            .edge_routes
            .get(&edge)
            .map_or(&[][..], |points| points.as_slice())
    }
}

fn remove_duplicate_points(
    points: &[Point],
    guard: &mut SourceRouteGuard<'_>,
) -> Result<Vec<Point>, Error> {
    let mut result = Vec::with_capacity(points.len());
    result.push(points[0]);
    for pair in points.windows(2) {
        guard.step()?;
        if pair[0] != pair[1] {
            result.push(pair[1]);
        }
    }
    if result.len() == 1 {
        let first = result[0];
        result.push(Point {
            x: first.x + 1.0,
            y: first.y,
        });
    }
    Ok(result)
}

fn check_cancel(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}
