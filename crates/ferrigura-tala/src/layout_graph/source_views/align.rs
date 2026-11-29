// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{alignment,stages,metrics}.go.

use crate::geometry::source_mul_add;

use std::cmp::Ordering;
use std::collections::HashSet;

use super::snapshot::placement_transaction::PlacementTransaction;
use super::{
    GraphArena, PlacementCandidate, PlacementTransactionOptions, SourceEdgeAbduction, ViewId,
    scoring::SourceEdgeLengthOptions,
};
use crate::layout_graph::geometry::{
    interval_gap, placement_precision_compare, segment_intersects_box,
};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::{Error, Point, geometry::Box};

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

#[cfg(test)]
mod cancellation_tests;

const AXIS_ALIGNMENT_TOLERANCE: f64 = 1.0;
const CONNECTED_NODE_GAP: f64 = 60.0;
const MAX_GRAPH_SIZE: f64 = 30_000.0;

struct AlignScore<'a> {
    view: ViewId,
    abductions: Option<&'a [SourceEdgeAbduction]>,
    cancellation: Cancellation<'a>,
}

impl AlignScore<'_> {
    fn measure(&self, arena: &mut GraphArena, include_containers: bool) -> Result<f64, Error> {
        let options = SourceEdgeLengthOptions {
            abductions: self.abductions,
            ..SourceEdgeLengthOptions::POSITIONED
        };
        let mut result = arena
            .source_edge_length(self.view, options, self.cancellation)
            .map_err(WorkError::into_layout_error)?;
        if include_containers {
            result += arena
                .source_container_alignment_cost(self.view, self.cancellation)
                .map_err(WorkError::into_layout_error)?;
        }
        Ok(result)
    }
}

struct AlignTrial<'a> {
    edge: usize,
    nodes: &'a [usize],
    delta: Point,
}

impl GraphArena {
    pub(crate) fn source_align(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        transactions: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        transactions
            .finish()
            .map_err(WorkError::into_layout_error)?;
        if self.view(view).cell_size == 0.0 {
            self.compute_cell_size(view);
        }
        let mut txn = self.begin_placement_transaction(
            view,
            PlacementTransactionOptions {
                affect_containers: true,
                ..Default::default()
            },
            transactions,
        )?;
        for _ in 0..100 {
            if !self.source_align_pass(view, cancellation, transactions, &mut txn)? {
                break;
            }
        }
        Ok(())
    }

    fn source_align_pass(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
        txn: &mut PlacementTransaction,
    ) -> Result<bool, Error> {
        if cancellation.reason().is_some() {
            return Err(Error::Cancelled);
        }
        let excluded_edges = self.source_alignment_tree_edges(view);
        let nodes = &self.view(view).nodes;
        let mut excluded: Vec<_> = self
            .node_to_tree(view)
            .into_iter()
            .flat_map(|map| nodes.iter().copied().filter(|node| map.contains_key(node)))
            .collect();
        excluded.extend(
            nodes
                .iter()
                .copied()
                .filter(|&node| self.ordered_graph.nodes[node].fixed_top_left.is_some()),
        );
        // The last slot is replaced by the opposite endpoint of each attempt.
        excluded.push(0);
        let mut sequence_abductions = Vec::new();
        for sequence in self.sequences(view).values() {
            sequence_abductions.extend_from_slice(&self.sequence_records[sequence.0].abductions);
        }
        let score = AlignScore {
            view,
            abductions: (!sequence_abductions.is_empty()).then_some(sequence_abductions.as_slice()),
            cancellation,
        };
        let initial_length = score.measure(self, false)?;
        let edges = self.view(view).edges.clone();
        let columns = edges
            .iter()
            .copied()
            .filter(|&edge| self.edge_has_table_column(edge))
            .collect::<Vec<_>>();
        let initial_columns = self.aligned_columns(&columns)?;
        let mut changed = false;
        for edge in edges {
            if excluded_edges.contains(&edge) || self.source_edge_axis_aligned(edge)? {
                continue;
            }
            let record = &self.ordered_graph.edges[edge];
            let (from, to) = (record.from, record.to);
            if self.node_state[from].hierarchy.is_some() || self.node_state[to].hierarchy.is_some()
            {
                continue;
            }
            txn.update_state(self, work)?;
            let delta = self.source_alignment_delta(view, edge)?;
            let table_edge = self.edge_has_table_column(edge);
            let mut best_score = score.measure(self, true)?;
            let mut best = None;
            for (side, opposite, delta) in [
                (from, to, delta),
                (
                    to,
                    from,
                    Point {
                        x: -delta.x,
                        y: -delta.y,
                    },
                ),
            ] {
                *excluded.last_mut().expect("opposite edge endpoint slot") = opposite;
                let moving = self.source_connected_node_set(view, side, &excluded);
                let (candidate, shift) = self.align_try_move(
                    &score,
                    AlignTrial {
                        edge,
                        nodes: &moving,
                        delta,
                    },
                    work,
                    txn,
                )?;
                let comparison = placement_precision_compare(candidate, best_score);
                if comparison == Ordering::Less || table_edge && comparison == Ordering::Equal {
                    best_score = candidate;
                    best = Some((moving, shift));
                }
            }
            if let Some((nodes, shift)) = best.filter(|(nodes, _)| !nodes.is_empty()) {
                let committed = txn.commit(self, cancellation, work, |arena, _| {
                    arena.align_translate(&nodes, shift)?;
                    Ok(PlacementCandidate::Accepted)
                })?;
                if committed == PlacementCandidate::Rejected {
                    return Err(Error::InvalidGraph);
                }
                changed = true;
            }
        }
        if !columns.is_empty() && changed && self.aligned_columns(&columns)? <= initial_columns {
            changed = placement_precision_compare(score.measure(self, true)?, initial_length)
                == Ordering::Less;
        }
        Ok(changed)
    }

    fn aligned_columns(&self, edges: &[usize]) -> Result<usize, Error> {
        let mut count = 0;
        for &edge in edges {
            count += usize::from(self.source_edge_axis_aligned(edge)?);
        }
        Ok(count)
    }

    fn align_try_move(
        &mut self,
        score: &AlignScore<'_>,
        trial: AlignTrial<'_>,
        work: &mut WorkGuard<'_>,
        txn: &mut PlacementTransaction,
    ) -> Result<(f64, Point), Error> {
        let mut best = f64::INFINITY;
        let mut shift = Point { x: 0.0, y: 0.0 };
        for delta in [
            Point {
                x: 0.0,
                y: trial.delta.y,
            },
            Point {
                x: trial.delta.x,
                y: 0.0,
            },
        ] {
            if placement_precision_compare(delta.x, 0.0) == Ordering::Equal
                && placement_precision_compare(delta.y, 0.0) == Ordering::Equal
            {
                continue;
            }
            if txn.commit(self, score.cancellation, work, |arena, _| {
                arena.align_shift(score.view, trial.edge, trial.nodes, delta)
            })? == PlacementCandidate::Accepted
            {
                let value = score.measure(self, true);
                txn.rollback(self);
                let value = value?;
                if placement_precision_compare(value, best) != Ordering::Greater {
                    best = value;
                    shift = delta;
                }
            }
        }
        Ok((best, shift))
    }

    fn source_alignment_tree_edges(&self, view: ViewId) -> HashSet<usize> {
        let mut edges = HashSet::new();
        for (&sentinel, roots) in self.trees(view) {
            let isolated = sentinel.is_some_and(|sentinel| {
                !self.node_state[sentinel].is_container
                    && self.ordered_graph.nodes[sentinel]
                        .incident_edges
                        .iter()
                        .all(|&edge| {
                            roots
                                .iter()
                                .any(|root| self.tree_records[root.0].sentinel_edge == Some(edge))
                        })
            });
            if isolated {
                edges.extend(
                    roots
                        .iter()
                        .filter_map(|root| self.tree_records[root.0].sentinel_edge),
                );
            }
            let mut walk = roots.to_vec();
            while let Some(tree) = walk.pop() {
                let tree = &self.tree_records[tree.0];
                if tree.parent.is_some()
                    && let Some(edge) = tree.sentinel_edge
                {
                    edges.insert(edge);
                }
                walk.extend(tree.children.iter().copied());
            }
        }
        edges
    }

    fn alignment_body(&self, node: usize) -> Result<Box, Error> {
        self.node_box(node)?.ok_or(Error::InvalidGraph)
    }

    fn edge_has_table_column(&self, edge: usize) -> bool {
        self.edge_columns
            .get(&edge)
            .is_some_and(|columns| columns.iter().any(Option::is_some))
    }

    fn source_edge_axis_aligned(&self, edge: usize) -> Result<bool, Error> {
        let record = &self.ordered_graph.edges[edge];
        let from = self.alignment_body(record.from)?;
        let to = self.alignment_body(record.to)?;
        let from_center = center(from);
        let to_center = center(to);
        let aligned = |a: f64, b: f64| (a - b).abs() < AXIS_ALIGNMENT_TOLERANCE;
        Ok(if self.edge_has_table_column(edge) {
            match self.source_alignment_column_ports(edge) {
                [Some(from), Some(to)] => aligned(from.y, to.y),
                [Some(from), None] => aligned(from.y, to_center.y),
                [None, Some(to)] => aligned(to.y, from_center.y),
                [None, None] => aligned(from.x, to.x) || aligned(from.right(), to.right()),
            }
        } else {
            aligned(from_center.y, to_center.y) || aligned(from_center.x, to_center.x)
        })
    }

    fn source_alignment_delta(&self, view: ViewId, edge: usize) -> Result<Point, Error> {
        let record = &self.ordered_graph.edges[edge];
        let from = self.alignment_body(record.from)?;
        let to = self.alignment_body(record.to)?;
        if self.edge_has_table_column(edge) {
            return Ok(match self.source_alignment_column_ports(edge) {
                [Some(source), Some(target)] => Point {
                    x: 0.0,
                    y: target.y - source.y,
                },
                [Some(source), None] => Point {
                    x: 0.0,
                    y: center(to).y - source.y,
                },
                [None, Some(target)] => Point {
                    x: 0.0,
                    y: target.y - center(from).y,
                },
                [None, None] => Point {
                    x: to.x - from.x,
                    y: 0.0,
                },
            });
        }

        let step = |node| -> Result<Box, Error> {
            let Some(sequence) = self.sequences(view).get(&node) else {
                return self.alignment_body(node);
            };
            let sequence = &self.sequence_records[sequence.0];
            let member = sequence
                .abductions
                .iter()
                .filter(|record| record.edge == edge)
                .find_map(|record| {
                    if record.current_from == Some(node) {
                        Some(record.original_from)
                    } else if record.current_to == Some(node) {
                        Some(record.original_to)
                    } else {
                        None
                    }
                })
                .flatten()
                .ok_or(Error::InvalidGraph)?;
            self.alignment_body(member)
        };
        let a = center(step(record.from)?);
        let b = center(step(record.to)?);
        let mut delta = Point {
            x: (b.x - a.x).round(),
            y: (b.y - a.y).round(),
        };
        let horizontal = from.right() < to.x || to.right() < from.x;
        let vertical = from.bottom() < to.y || to.bottom() < from.y;
        match (horizontal, vertical) {
            (true, false) => delta.x = 0.0,
            (false, true) => delta.y = 0.0,
            _ => {
                if interval_gap([from.x, from.right()], [to.x, to.right()]) < CONNECTED_NODE_GAP {
                    delta.y = 0.0;
                }
                if interval_gap([from.y, from.bottom()], [to.y, to.bottom()]) < CONNECTED_NODE_GAP {
                    delta.x = 0.0;
                }
            }
        }
        Ok(delta)
    }

    fn align_shift(
        &mut self,
        view: ViewId,
        edge: usize,
        nodes: &[usize],
        delta: Point,
    ) -> Result<PlacementCandidate, Error> {
        self.align_translate(nodes, delta)?;
        let [top, bottom] = self.source_graph_bounds(view, true)?;
        if !(bottom.x - top.x <= MAX_GRAPH_SIZE && bottom.y - top.y <= MAX_GRAPH_SIZE) {
            return Ok(PlacementCandidate::Rejected);
        }
        let record = &self.ordered_graph.edges[edge];
        let [from, to] = [record.from, record.to];
        let a = center(self.alignment_body(from)?);
        let b = center(self.alignment_body(to)?);
        for &obstacle in &self.view(view).nodes {
            if self.is_descendant_of(from, obstacle)
                || self.is_descendant_of(to, obstacle)
                || self.is_descendant_of(obstacle, from)
                || self.is_descendant_of(obstacle, to)
            {
                continue;
            }
            if self.node_box(obstacle)?.is_some_and(|body| {
                segment_intersects_box(
                    Some(a),
                    Some(b),
                    Some([[body.x, body.right()], [body.y, body.bottom()]]),
                )
            }) {
                return Ok(PlacementCandidate::Rejected);
            }
        }
        Ok(PlacementCandidate::Accepted)
    }

    fn align_translate(&mut self, nodes: &[usize], delta: Point) -> Result<(), Error> {
        for &node in nodes {
            let position = self.node_state[node]
                .top_left
                .as_mut()
                .ok_or(Error::InvalidGraph)?;
            position.x += delta.x;
            position.y += delta.y;
        }
        Ok(())
    }
}

fn center(body: Box) -> Point {
    let half = source_mul_add;
    Point {
        x: half(body.width, 0.5, body.x),
        y: half(body.height, 0.5, body.y),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::layout_graph::source_views::tests::arena;
    use crate::limits::{CancelReason, WorkErrorKind};

    #[test]
    fn container_alignment_stops_in_the_first_source_pair_scan() {
        let mut arena = arena(130, &[]);
        let view = arena.root();
        for (index, state) in arena.node_state.iter_mut().enumerate() {
            let coordinate = index as f64 * 20.0;
            state.is_container = true;
            state.top_left = Some(Point {
                x: coordinate,
                y: coordinate,
            });
        }
        let polls = Cell::new(0);
        let cancel = || {
            polls.set(polls.get() + 1);
            (polls.get() == 3).then_some(CancelReason::Cancelled)
        };
        let observed = arena.source_container_alignment_cost(view, Cancellation::Poll(&cancel));
        assert!(matches!(observed, Err(error)
            if error.kind == WorkErrorKind::Cancelled(CancelReason::Cancelled)));
        assert_eq!(polls.get(), 3);
        assert_eq!(arena.view(view).routing_costs().non_center_port, 0.0);
    }
}
