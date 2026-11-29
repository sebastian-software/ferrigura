// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/symmetry.go.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::overlap::box_orientation;
use super::{
    GraphArena, PlacementCandidate, PlacementTransaction, PlacementTransactionOptions, ViewId,
};
use crate::geometry::Box;
use crate::layout_graph::bounds::bounding_box_values;
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::{Error, Point};

#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{BalanceSymmetryScenario, balance_symmetry_checkpoints};
#[cfg(test)]
mod tests;

impl GraphArena {
    pub(crate) fn balance_source_symmetry(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        work.finish().map_err(WorkError::into_layout_error)?;
        if self.view(view).nodes.is_empty() {
            return Ok(());
        }
        let mut prior = None;
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.balance_source_nodes(view, cancellation, work, &mut prior)
        }));
        if !matches!(result, Ok(Ok(())))
            && let Some(first) = prior
        {
            first.rollback(self);
        }
        match result {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn balance_source_nodes(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
        prior: &mut Option<PlacementTransaction>,
    ) -> Result<(), Error> {
        let mut peers = Vec::new();
        let mut seen = HashSet::new();
        for index in 0..self.view(view).nodes.len() {
            let node = self.view(view).nodes[index];
            if !self.simple_balance_node(view, node)
                || !self.balance_peers(node, &mut peers, &mut seen)?
            {
                continue;
            }
            if self.source_axis_score(&peers) != 1.0 {
                let count = i64::try_from(peers.len()).map_err(|_| Error::WorkLimit)?;
                work.add(count).map_err(WorkError::into_layout_error)?;
                if !self.peers_share_center_axis(&peers)? {
                    continue;
                }
            }
            let mut areas = peers.iter().map(|&node| {
                let node = &self.ordered_graph.nodes[node];
                node.width * node.height
            });
            let maximum = areas.clone().fold(f64::NEG_INFINITY, f64::max);
            if areas.any(|area| area < 0.5 * maximum) {
                continue;
            }
            let vertical = matches!(
                box_orientation(self.node_box(peers[0])?, self.node_box(peers[1])?),
                Some(0 | 4)
            );
            let mut transaction = self.begin_placement_transaction_with_guard(
                view,
                PlacementTransactionOptions {
                    affect_containers: true,
                    ..PlacementTransactionOptions::default()
                },
                work,
            )?;
            let result = transaction.commit(self, cancellation, work, |arena, _| {
                let (minimum, maximum) =
                    bounding_box_values(&peers, |node| arena.bounds_node(node))
                        .map_err(|error| error.into_layout_error())?;
                let own = arena.node_box(node)?.ok_or(Error::InvalidGraph)?;
                let delta = if vertical {
                    Point {
                        x: 0.0,
                        y: (minimum.y + (maximum.y - minimum.y) / 2.0 - center(own).y).floor(),
                    }
                } else {
                    Point {
                        x: (minimum.x + (maximum.x - minimum.x) / 2.0 - center(own).x).floor(),
                        y: 0.0,
                    }
                };
                arena.move_node_with_children(node, delta)?;
                Ok(PlacementCandidate::Accepted)
            });
            if prior.is_none() {
                *prior = Some(transaction);
            }
            result?;
        }
        work.finish().map_err(WorkError::into_layout_error)
    }

    fn simple_balance_node(&self, view: ViewId, node: usize) -> bool {
        let state = &self.node_state[node];
        !state.is_container
            && !state.is_cluster_vessel
            && !self.trees(view).contains_key(&Some(node))
            && !self.sequences(view).contains_key(&node)
            && state.cluster.is_none()
            && state.hierarchy.is_none()
    }

    fn balance_peers(
        &self,
        node: usize,
        peers: &mut Vec<usize>,
        seen: &mut HashSet<usize>,
    ) -> Result<bool, Error> {
        peers.clear();
        seen.clear();
        let body = self.node_box(node)?;
        for edges in self.ordered_graph.nodes[node].incident_edges.windows(2) {
            if edges.iter().any(|edge| {
                self.edge_columns
                    .get(edge)
                    .is_some_and(|columns| columns.iter().any(Option::is_some))
            }) {
                continue;
            }
            let adjacent = |slot| {
                let edge: &crate::layout_graph::LayoutEdge = &self.ordered_graph.edges[slot];
                if edge.from == node {
                    edge.to
                } else {
                    edge.from
                }
            };
            let [first, second] = [adjacent(edges[0]), adjacent(edges[1])];
            if sides(box_orientation(body, self.node_box(first)?))
                & sides(box_orientation(body, self.node_box(second)?))
                == 0
            {
                return Ok(false);
            }
            peers.extend(
                [first, second]
                    .into_iter()
                    .filter(|&peer| seen.insert(peer)),
            );
        }
        Ok(peers.len() >= 2)
    }

    fn peers_share_center_axis(&self, peers: &[usize]) -> Result<bool, Error> {
        let position = |node| self.node_box(node)?.map(center).ok_or(Error::InvalidGraph);
        let origin = position(peers[0])?;
        let (mut same_x, mut same_y) = (true, true);
        for &node in &peers[1..] {
            let peer = position(node)?;
            same_x &= peer.x == origin.x;
            same_y &= peer.y == origin.y;
        }
        Ok(same_x != same_y)
    }
}

fn center(body: Box) -> Point {
    Point {
        x: body.x + body.width / 2.0,
        y: body.y + body.height / 2.0,
    }
}

fn sides(orientation: Option<i8>) -> u8 {
    const TOP: u8 = 1;
    const RIGHT: u8 = 2;
    const BOTTOM: u8 = 4;
    const LEFT: u8 = 8;
    match orientation {
        Some(-3) => LEFT | BOTTOM,
        Some(-2) => LEFT,
        Some(-1) => LEFT | TOP,
        Some(0) => TOP,
        Some(1) => TOP | RIGHT,
        Some(2) => RIGHT,
        Some(3) => RIGHT | BOTTOM,
        Some(4) => BOTTOM,
        _ => 0,
    }
}
