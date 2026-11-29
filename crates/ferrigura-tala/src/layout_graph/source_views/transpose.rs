// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/transpose.go.

use crate::geometry::source_mul_add;

use super::{
    GraphArena, PlacementCandidate, PlacementTransactionOptions, SourceEdgeAbduction, SplitError,
    SplitOptions, ViewId, scoring::SourceEdgeLengthOptions,
};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};
use crate::{Error, Point};

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

#[derive(Debug)]
struct TransposePlan {
    center: usize,
    nodes: Vec<usize>,
}

struct TransposeRequest<'a> {
    view: ViewId,
    edge_abductions: Option<&'a [SourceEdgeAbduction]>,
    cancellation: Cancellation<'a>,
}

impl GraphArena {
    pub(crate) fn transpose_all(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let request = TransposeRequest {
            view,
            edge_abductions: None,
            cancellation,
        };
        self.transpose_all_with_score(&request, work, Self::transpose_score)
    }

    pub(super) fn transpose_source_node(
        &mut self,
        view: ViewId,
        node: usize,
        edge_abductions: Option<&[SourceEdgeAbduction]>,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let request = TransposeRequest {
            view,
            edge_abductions,
            cancellation,
        };
        self.transpose_with_score(&request, node, work, Self::transpose_score)
    }

    fn transpose_score(
        &mut self,
        request: &TransposeRequest<'_>,
        node: usize,
    ) -> Result<f64, Error> {
        let options = SourceEdgeLengthOptions {
            abductions: request.edge_abductions,
            ..SourceEdgeLengthOptions::POSITIONED
        };
        let cancellation = request.cancellation;
        if request.edge_abductions.is_none() {
            return self
                .source_edge_length(request.view, options, cancellation)
                .map_err(crate::Error::from_cancellation);
        }
        let mut sum = self
            .source_node_edge_length(node, options, cancellation)
            .map_err(crate::Error::from_cancellation)?;
        let incident = self.ordered_graph.nodes[node].incident_edges.clone();
        for slot in incident {
            let edge = &self.ordered_graph.edges[slot];
            let adjacent = if edge.from == node {
                edge.to
            } else {
                edge.from
            };
            sum += self
                .source_node_edge_length(adjacent, options, cancellation)
                .map_err(crate::Error::from_cancellation)?;
        }
        Ok(sum)
    }

    fn transpose_all_with_score(
        &mut self,
        request: &TransposeRequest<'_>,
        work: &mut WorkGuard<'_>,
        mut score: impl FnMut(&mut Self, &TransposeRequest<'_>, usize) -> Result<f64, Error>,
    ) -> Result<(), Error> {
        work.finish().map_err(WorkError::into_layout_error)?;
        self.compute_cell_size(request.view);
        for node in self.view(request.view).nodes.clone() {
            self.transpose_with_score(request, node, work, &mut score)?;
        }
        Ok(())
    }

    fn transpose_with_score(
        &mut self,
        request: &TransposeRequest<'_>,
        node: usize,
        work: &mut WorkGuard<'_>,
        mut score: impl FnMut(&mut Self, &TransposeRequest<'_>, usize) -> Result<f64, Error>,
    ) -> Result<bool, Error> {
        let Some(plan) = self.plan_transpose(
            request.view,
            node,
            request.edge_abductions,
            request.cancellation,
            work,
            |_| {},
        )?
        else {
            return Ok(false);
        };
        let mut best = score(self, request, node)?;
        let mut best_rotations = None;
        let mut transaction = self.begin_placement_transaction(
            request.view,
            PlacementTransactionOptions {
                affect_containers: true,
                stable_structure: true,
                ..Default::default()
            },
            work,
        )?;
        let rotate = |arena: &mut Self, rotations, work: &mut WorkGuard<'_>| {
            for &node in &plan.nodes {
                arena.rotate_around(
                    request.view,
                    node,
                    plan.center,
                    rotations,
                    request.edge_abductions.is_some(),
                )?;
                if arena.node_state[node].is_cluster_vessel {
                    let &cluster = arena
                        .clusters(request.view)
                        .get(&node)
                        .ok_or(Error::InvalidGraph)?;
                    arena.optimize_cluster_flip(cluster, request.cancellation, work)?;
                }
            }
            Ok(PlacementCandidate::Accepted)
        };
        for rotations in 1..=3 {
            let result = transaction.commit(self, request.cancellation, work, |arena, work| {
                rotate(arena, rotations, work)
            })?;
            if result == PlacementCandidate::Accepted {
                let length = score(self, request, node);
                transaction.rollback(self);
                let length = length?;
                // geo.PrecisionCompare treats only differences strictly below
                // the threshold as ties, retaining the first accepted turn.
                if length < best && (best - length) >= 0.0001 {
                    best = length;
                    best_rotations = Some(rotations);
                }
            }
        }
        if let Some(rotations) = best_rotations {
            let result = transaction.commit(self, request.cancellation, work, |arena, work| {
                rotate(arena, rotations, work)
            })?;
            if result == PlacementCandidate::Rejected {
                return Err(Error::InvalidGraph);
            }
        }
        Ok(best_rotations.is_some())
    }

    fn plan_transpose(
        &self,
        view: ViewId,
        node: usize,
        edge_abductions: Option<&[SourceEdgeAbduction]>,
        cancellation: Cancellation<'_>,
        work: &WorkGuard<'_>,
        observe_reachability: impl FnOnce(i64),
    ) -> Result<Option<TransposePlan>, Error> {
        work.finish().map_err(WorkError::into_layout_error)?;
        let body = &self.ordered_graph.nodes[node];
        if self.node_state[node].hierarchy.is_some()
            || self
                .node_to_tree(view)
                .is_some_and(|trees| trees.contains_key(&node))
            || self.trees(view).contains_key(&Some(node))
            || body.fixed_top_left.is_some()
            || edge_abductions.unwrap_or_default().iter().any(|edge| {
                [
                    edge.original_from,
                    edge.original_to,
                    edge.current_from,
                    edge.current_to,
                ]
                .contains(&Some(node))
            })
            || !matches!(body.incident_edges.len(), 1 | 2)
        {
            return Ok(None);
        }
        let mut reach =
            WorkGuard::new(cancellation, "TransposeReachability", MAX_ENGINE_WORK_UNITS)
                .map_err(WorkError::into_layout_error)?;
        let result = self.choose_transpose_nodes(node, edge_abductions.is_some(), &mut reach);
        observe_reachability(reach.used());
        result
    }

    fn choose_transpose_nodes(
        &self,
        node: usize,
        scoped: bool,
        reach: &mut WorkGuard<'_>,
    ) -> Result<Option<TransposePlan>, Error> {
        let adjacency = |slot: usize| {
            let edge = &self.ordered_graph.edges[slot];
            if edge.from == node {
                edge.to
            } else {
                edge.from
            }
        };
        let related = |adjacent| {
            self.is_descendant_of(adjacent, node) || self.is_descendant_of(node, adjacent)
        };
        let mut reachable = |start, containers, ignore: &[usize]| {
            self.source_reachable(
                start,
                SplitOptions {
                    include_containers: containers,
                    include_nears: false,
                    traverse_trees: true,
                },
                ignore,
                reach,
            )
            .map_err(SplitError::into_layout_error)
        };
        let edges = &self.ordered_graph.nodes[node].incident_edges;
        let a = adjacency(edges[0]);
        if related(a) {
            return Ok(None);
        }
        let (center, moving_ancestor, mut nodes) = if let Some(&second) = edges.get(1) {
            let b = adjacency(second);
            if related(b) {
                return Ok(None);
            }
            let ancestor_a = self.source_shared_container(node, a);
            let ancestor_b = self.source_shared_container(node, b);
            let ignore_a = [Some(node), ancestor_a];
            let ignore_b = [Some(node), ancestor_b];
            let ignore_a = ignore_a.map(|slot| slot.unwrap_or(node));
            let ignore_b = ignore_b.map(|slot| slot.unwrap_or(node));
            if reachable(a, true, &ignore_a)?.contains(&b)
                || self.is_diagonal_for_transpose(node, a)
                || self.is_diagonal_for_transpose(node, b)
            {
                return Ok(None);
            }
            let side_a = reachable(a, false, &ignore_a)?;
            let side_b = reachable(b, false, &ignore_b)?;
            if side_a.len() >= side_b.len() {
                (a, ancestor_b, side_b)
            } else {
                (b, ancestor_a, side_a)
            }
        } else {
            if self.is_diagonal_for_transpose(node, a) {
                return Ok(None);
            }
            (a, self.source_shared_container(node, a), Vec::new())
        };
        if scoped {
            nodes.push(node);
        } else {
            let mut root = node;
            while self.owning_container(root) != moving_ancestor {
                root = self.owning_container(root).ok_or(Error::InvalidGraph)?;
            }
            nodes = reachable(root, false, &[center])?;
            if nodes
                .iter()
                .any(|&root| self.is_descendant_of(center, root))
            {
                return Ok(None);
            }
        }
        reach.finish().map_err(WorkError::into_layout_error)?;
        if nodes.iter().any(|&root| {
            self.node_state[root].top_left.is_some()
                && self.ordered_graph.nodes[root].fixed_top_left.is_some()
        }) {
            return Ok(None);
        }
        Ok(Some(TransposePlan { center, nodes }))
    }

    fn is_diagonal_for_transpose(&self, node: usize, other: usize) -> bool {
        let Some((a, b)) = self.node_state[node]
            .top_left
            .zip(self.node_state[other].top_left)
        else {
            return false;
        };
        let node = &self.ordered_graph.nodes[node];
        let other = &self.ordered_graph.nodes[other];
        (a.x + node.width < b.x || b.x + other.width < a.x)
            && (a.y + node.height < b.y || b.y + other.height < a.y)
    }

    fn rotate_around(
        &mut self,
        view: ViewId,
        node: usize,
        center: usize,
        times: usize,
        round_to_cell: bool,
    ) -> Result<(), Error> {
        let cell_size = self.view(view).cell_size;
        for _ in 0..times {
            let node_position = self.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
            let anchor_position = self.node_state[center]
                .top_left
                .ok_or(Error::InvalidGraph)?;
            let body = &self.ordered_graph.nodes[node];
            let anchor = &self.ordered_graph.nodes[center];
            let translated_x = sub_half(
                add_half(node_position.x, body.width) - anchor_position.x,
                anchor.width,
            );
            let translated_y = sub_half(
                add_half(node_position.y, body.height) - anchor_position.y,
                anchor.height,
            );
            let mut x = sub_half(
                add_half(-translated_y + anchor_position.x, anchor.width),
                body.width,
            )
            .round();
            let mut y = sub_half(
                add_half(translated_x + anchor_position.y, anchor.height),
                body.height,
            )
            .round();
            if round_to_cell {
                let cell = cell_size as i64;
                if cell == 0 {
                    return Err(Error::InvalidGraph);
                }
                if x as i64 % cell != 0 {
                    x = (x / cell_size).round() * cell_size;
                }
                if y as i64 % cell != 0 {
                    y = (y / cell_size).round() * cell_size;
                }
            }
            self.move_node_to(node, Point { x, y })?;
        }
        Ok(())
    }
}

fn add_half(value: f64, size: f64) -> f64 {
    source_mul_add(size, 0.5, value)
}

fn sub_half(value: f64, size: f64) -> f64 {
    if cfg!(target_arch = "aarch64") {
        size.mul_add(-0.5, value)
    } else {
        value - size / 2.0
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::super::tests::arena;
    use super::*;
    use crate::limits::CancelReason;

    #[test]
    fn rejects_a_diagonal_second_neighbor_after_checking_connectivity() {
        let mut arena = arena(4, &[[0, 1], [0, 2], [1, 3]]);
        let view = arena.root();
        for (state, [x, y]) in
            arena
                .node_state
                .iter_mut()
                .zip([[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0]])
        {
            state.top_left = Some(Point { x, y });
        }
        arena.view_mut(view).cell_size = 10.0;
        let work = WorkGuard::new(Cancellation::None, "Transpose", i64::MAX).unwrap();
        let mut reach = None;
        let decision = arena
            .plan_transpose(view, 0, None, Cancellation::None, &work, |used| {
                reach = Some(used)
            })
            .unwrap();
        assert!(decision.is_none());
        assert!(reach.is_some_and(|units| units > 0));
        assert_eq!(arena.node_state[0].top_left, Some(Point { x: 0.0, y: 0.0 }));
    }

    #[test]
    fn cancellation_inside_reachability_keeps_every_position() {
        let mut edges = vec![[1, 2], [0, 3]];
        edges.extend((4..133).map(|node| [node - 1, node]));
        let mut arena = arena(133, &edges);
        let view = arena.root();
        arena.node_state[0].is_container = true;
        arena.ordered_graph.nodes[1].parent = Some(0);
        arena.containers_mut(view).insert(Some(0), vec![1]);
        for (node, [x, y, size]) in [[0.0, 0.0, 20.0], [1.0, 1.0, 5.0], [100.0, 0.0, 5.0]]
            .into_iter()
            .enumerate()
        {
            arena.node_state[node].top_left = Some(Point { x, y });
            arena.ordered_graph.nodes[node].width = size;
            arena.ordered_graph.nodes[node].height = size;
        }
        for node in 3..133 {
            arena.node_state[node].top_left = Some(Point {
                x: f64::from(u32::try_from((node - 3) * 10).unwrap()),
                y: 50.0,
            });
            arena.ordered_graph.nodes[node].id = i64::try_from(node + 7).unwrap();
            arena.ordered_graph.nodes[node].width = 5.0;
            arena.ordered_graph.nodes[node].height = 5.0;
        }
        let positions = || {
            arena
                .node_state
                .iter()
                .map(|state| state.top_left)
                .collect::<Vec<_>>()
        };
        let before = positions();
        let polls = Cell::new(0);
        let poll = || {
            polls.set(polls.get() + 1);
            (polls.get() == 4).then_some(CancelReason::Cancelled)
        };
        let cancellation = Cancellation::Poll(&poll);
        let work = WorkGuard::new(cancellation, "SourceTransposeWitness", i64::MAX).unwrap();
        let mut reached = None;
        assert!(matches!(
            arena.plan_transpose(view, 1, None, cancellation, &work, |used| reached =
                Some(used)),
            Err(Error::Cancelled)
        ));
        assert_eq!(polls.get(), 4);
        assert_eq!(reached, Some(64));
        assert_eq!(positions(), before);
    }
}
