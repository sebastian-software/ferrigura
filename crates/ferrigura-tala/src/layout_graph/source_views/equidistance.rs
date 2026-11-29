// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/equidistance.go.

use crate::geometry::source_mul_add;

use std::cmp::Ordering;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::snapshot::placement_transaction::PlacementTransaction;
use super::{
    GraphArena, PlacementCandidate, PlacementTransactionOptions, SplitError, SplitOptions, ViewId,
    scoring::SourceEdgeLengthOptions,
};
use crate::layout_graph::geometry::placement_precision_compare;
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};
use crate::{Error, Point, geometry::Box};

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

const STAGE: &str = "Equidistance";

#[derive(Clone, Copy)]
enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    fn range(self, body: Box) -> [f64; 2] {
        match self {
            Self::Horizontal => [body.x, body.right()],
            Self::Vertical => [body.y, body.bottom()],
        }
    }

    fn dimension(self, body: Box) -> f64 {
        match self {
            Self::Horizontal => body.width,
            Self::Vertical => body.height,
        }
    }

    fn shift(self, amount: f64) -> Point {
        match self {
            Self::Horizontal => Point { x: amount, y: 0.0 },
            Self::Vertical => Point { x: 0.0, y: amount },
        }
    }
}

struct EquidistancePlan {
    pivot: usize,
    connected: Vec<usize>,
    delta: Point,
}

struct EquidistanceWork<'a, 'transaction, 'reach> {
    transactions: &'a mut WorkGuard<'transaction>,
    reachable: &'a mut WorkGuard<'reach>,
}

impl GraphArena {
    pub(crate) fn source_equidistance(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        transactions: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        self.source_equidistance_observed(view, cancellation, transactions, |_, _| {})
    }

    fn source_equidistance_observed(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        transactions: &mut WorkGuard<'_>,
        mut observe_work: impl FnMut(Option<i64>, Option<i64>),
    ) -> Result<bool, Error> {
        transactions
            .finish()
            .map_err(WorkError::into_layout_error)?;
        self.validate_source_view(view, cancellation, STAGE)
            .map_err(super::preflight::PreflightError::into_layout_error)?;
        let nodes = self.view(view).nodes.clone();

        let mut position_work = WorkGuard::new(cancellation, STAGE, MAX_ENGINE_WORK_UNITS)
            .map_err(WorkError::into_layout_error)?;
        let snapshots = self.snapshot_source_positions(&nodes, &mut position_work);
        let position_units = Some(position_work.used());
        observe_work(position_units, None);
        let snapshots = snapshots?;

        let mut reachable = WorkGuard::new(
            cancellation,
            "EquidistanceReachability",
            MAX_ENGINE_WORK_UNITS,
        )
        .map_err(WorkError::into_layout_error)?;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut work = EquidistanceWork {
                transactions,
                reachable: &mut reachable,
            };
            self.source_equidistance_parts(view, &nodes, cancellation, &mut work)
        }));
        if !matches!(result, Ok(Ok(_))) {
            for snapshot in snapshots {
                snapshot.restore(self);
            }
        }
        observe_work(position_units, Some(reachable.used()));
        match result {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn source_equidistance_parts(
        &mut self,
        view: ViewId,
        nodes: &[usize],
        cancellation: Cancellation<'_>,
        work: &mut EquidistanceWork<'_, '_, '_>,
    ) -> Result<bool, Error> {
        let mut horizontal = false;
        let mut vertical = false;
        for &node in nodes {
            horizontal |=
                self.source_equidistance_node(view, node, Axis::Horizontal, cancellation, work)?;
            vertical |=
                self.source_equidistance_node(view, node, Axis::Vertical, cancellation, work)?;
        }
        for (axis, moved) in [(Axis::Horizontal, horizontal), (Axis::Vertical, vertical)] {
            if !moved {
                continue;
            }
            for _ in 0..5 {
                let mut moved_again = false;
                for &node in nodes {
                    moved_again |=
                        self.source_equidistance_node(view, node, axis, cancellation, work)?;
                }
                if !moved_again {
                    break;
                }
            }
        }
        work.reachable
            .finish()
            .map_err(WorkError::into_layout_error)?;
        Ok(horizontal || vertical)
    }

    fn source_equidistance_node(
        &mut self,
        view: ViewId,
        node: usize,
        axis: Axis,
        cancellation: Cancellation<'_>,
        work: &mut EquidistanceWork<'_, '_, '_>,
    ) -> Result<bool, Error> {
        if cancellation.reason().is_some() {
            return Err(Error::Cancelled);
        }
        if self.node_state[node].hierarchy.is_some()
            || self
                .node_to_tree(view)
                .is_some_and(|trees| trees.contains_key(&node))
            || self.trees(view).contains_key(&Some(node))
            || self.ordered_graph.nodes[node].fixed_top_left.is_some()
        {
            return Ok(false);
        }

        let Some(plan) = self.plan_equidistance(node, axis, work.reachable)? else {
            return Ok(false);
        };
        if plan.delta.x == 0.0 && plan.delta.y == 0.0 {
            return cancellation
                .reason()
                .map_or(Ok(false), |_| Err(Error::Cancelled));
        }
        let original = self
            .source_edge_length(view, SourceEdgeLengthOptions::POSITIONED, cancellation)
            .map_err(crate::Error::from_cancellation)?;
        let mut transaction = self.begin_placement_transaction(
            view,
            PlacementTransactionOptions {
                affect_containers: true,
                ..Default::default()
            },
            work.transactions,
        )?;

        let EquidistancePlan {
            pivot,
            mut connected,
            delta,
        } = plan;
        let solo = [pivot];
        let solo_trial = self.equidistance_trial(
            view,
            cancellation,
            &mut transaction,
            work.transactions,
            &solo,
            delta,
            original,
        )?;
        let group_trial = if connected.is_empty() {
            0.0
        } else {
            connected.push(pivot);
            self.equidistance_trial(
                view,
                cancellation,
                &mut transaction,
                work.transactions,
                &connected,
                delta,
                original,
            )?
        };
        if solo_trial == 0.0 && group_trial == 0.0 {
            return Ok(false);
        }
        let choose_solo = if solo_trial == 0.0 && group_trial > 0.0 {
            false
        } else if solo_trial > 0.0 && group_trial == 0.0 {
            true
        } else {
            placement_precision_compare(solo_trial, group_trial) == Ordering::Less
        };
        let selected = if choose_solo {
            &solo[..]
        } else {
            &connected[..]
        };
        let last = transaction.commit(self, cancellation, work.transactions, |arena, _| {
            arena.move_equidistance_roots(selected, delta)
        })?;
        if last == PlacementCandidate::Rejected {
            return Err(Error::InvalidGraph);
        }
        Ok(true)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "A candidate measures the shared source transaction's positioned trial."
    )]
    fn equidistance_trial(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        transaction: &mut PlacementTransaction,
        work: &mut WorkGuard<'_>,
        roots: &[usize],
        delta: Point,
        original: f64,
    ) -> Result<f64, Error> {
        if transaction.commit(self, cancellation, work, |arena, _| {
            arena.move_equidistance_roots(roots, delta)
        })? == PlacementCandidate::Rejected
        {
            return Ok(0.0);
        }
        let length = self
            .source_edge_length(view, SourceEdgeLengthOptions::POSITIONED, cancellation)
            .map_err(crate::Error::from_cancellation);
        transaction.rollback(self);
        let length = length?;
        Ok(
            if placement_precision_compare(length, original) == Ordering::Greater {
                0.0
            } else {
                length
            },
        )
    }

    fn move_equidistance_roots(
        &mut self,
        roots: &[usize],
        delta: Point,
    ) -> Result<PlacementCandidate, Error> {
        for &node in roots {
            self.move_node_with_children(node, delta)?;
        }
        Ok(PlacementCandidate::Accepted)
    }

    fn plan_equidistance(
        &self,
        original: usize,
        axis: Axis,
        reach: &mut WorkGuard<'_>,
    ) -> Result<Option<EquidistancePlan>, Error> {
        let incidence = &self.ordered_graph.nodes[original].incident_edges;
        if incidence.is_empty() {
            return Ok(None);
        }
        let pivot = self.equidistance_body(original)?;
        let [low, high] = axis.range(pivot);
        let adjacent = |slot: usize| {
            let e = &self.ordered_graph.edges[slot];
            if e.from == original { e.to } else { e.from }
        };
        let related = |a, b| self.is_descendant_of(a, b) || self.is_descendant_of(b, a);
        let mut back: Option<(usize, f64)> = None;
        let mut front: Option<(usize, f64)> = None;
        for &slot in incidence {
            let other = adjacent(slot);
            if related(original, other) {
                return Ok(None);
            }
            let [start, end] = axis.range(self.equidistance_body(other)?);
            if end < low && back.is_none_or(|(_, closest)| end > closest) {
                back = Some((other, end));
            }
            if start > high && front.is_none_or(|(_, closest)| start < closest) {
                front = Some((other, start));
            }
        }
        let (Some((mut back, _)), Some((mut front, _))) = (back, front) else {
            return Ok(None);
        };
        let blockers = [original, back, front];
        let mut connected = Vec::new();
        for &slot in incidence {
            let peer = adjacent(slot);
            if peer == back || peer == front {
                continue;
            }
            let body = self.equidistance_body(peer)?;
            let x_separate = body.x > pivot.right() || pivot.x > body.right();
            let y_separate = body.y > pivot.bottom() || pivot.y > body.bottom();
            let perpendicular = match axis {
                Axis::Horizontal => y_separate && !x_separate,
                Axis::Vertical => x_separate && !y_separate,
            };
            if !perpendicular || related(peer, back) || related(peer, front) {
                continue;
            }
            let options = SplitOptions {
                include_containers: false,
                include_nears: true,
                traverse_trees: true,
            };
            for movable in self
                .source_reachable(peer, options, &blockers, reach)
                .map_err(SplitError::into_layout_error)?
            {
                if !connected.contains(&movable) {
                    connected.push(movable);
                }
            }
        }
        if connected
            .iter()
            .any(|&node| self.ordered_graph.nodes[node].fixed_top_left.is_some())
        {
            connected.clear();
        }

        let ancestor_back = self.source_shared_container(original, back);
        let ancestor_front = self.source_shared_container(original, front);
        let mut mover = original;
        while let Some(parent) = self.owning_container(mover) {
            if self.is_descendant_of(back, parent) || self.is_descendant_of(front, parent) {
                break;
            }
            mover = parent;
        }
        let body = self.equidistance_body(mover)?;
        let [low, high] = axis.range(body);
        while self.owning_container(back) != ancestor_back {
            let frame = self.owning_container(back).ok_or(Error::InvalidGraph)?;
            if axis.range(self.equidistance_body(frame)?)[1].partial_cmp(&low)
                != Some(Ordering::Less)
            {
                break;
            }
            back = frame;
        }
        while self.owning_container(front) != ancestor_front {
            let frame = self.owning_container(front).ok_or(Error::InvalidGraph)?;
            if axis.range(self.equidistance_body(frame)?)[0].partial_cmp(&high)
                != Some(Ordering::Greater)
            {
                break;
            }
            front = frame;
        }
        let gap = (axis.range(self.equidistance_body(back)?)[1]
            + axis.range(self.equidistance_body(front)?)[0])
            / 2.0;
        let centered = source_mul_add(axis.dimension(body), -0.5, gap).round();
        let delta = axis.shift(centered - low);
        Ok(Some(EquidistancePlan {
            pivot: mover,
            connected,
            delta,
        }))
    }

    fn equidistance_body(&self, node: usize) -> Result<Box, Error> {
        self.node_box(node)?.ok_or(Error::InvalidGraph)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::layout_graph::source_views::tests::arena;
    use crate::limits::CancelReason;

    fn place(arena: &mut GraphArena, node: usize, x: f64, y: f64, size: f64) {
        arena.node_state[node].top_left = Some(Point { x, y });
        let body = &mut arena.ordered_graph.nodes[node];
        body.width = size;
        body.height = size;
    }

    #[test]
    fn source_equidistance_keeps_an_already_centered_node_in_place() {
        let mut arena = arena(3, &[[0, 1], [1, 2]]);
        let view = arena.root();
        arena.containers_mut(view).clear();
        for node in 0..3 {
            place(&mut arena, node, node as f64 * 120.0, 0.0, 40.0);
        }
        for edge in &mut arena.ordered_graph.edges {
            edge.target_arrow = false;
        }
        let mut work = WorkGuard::new(Cancellation::None, "Equidistance", 1_000_000_000).unwrap();
        assert!(
            !arena
                .source_equidistance(view, Cancellation::None, &mut work)
                .unwrap()
        );
        assert_eq!(
            arena.node_state[1].top_left,
            Some(Point { x: 120.0, y: 0.0 })
        );
        assert_eq!(work.used(), 0);
    }

    #[test]
    fn source_equidistance_mid_reachability_cancellation_restores_all_positions() {
        let mut edges = vec![[0, 1], [0, 2], [0, 3]];
        edges.extend((4..134).map(|node| [node - 1, node]));
        let mut arena = arena(134, &edges);
        let view = arena.root();
        arena.containers_mut(view).clear();
        for (node, [x, y]) in [[0.0, 0.0], [-30.0, 0.0], [30.0, 0.0], [0.0, -30.0]]
            .into_iter()
            .enumerate()
        {
            place(&mut arena, node, x, y, 10.0);
        }
        for node in 4..134 {
            place(
                &mut arena,
                node,
                0.0,
                -50.0 - (node - 4) as f64 * 20.0,
                10.0,
            );
            arena.ordered_graph.nodes[node].id = node as i64 + 6;
        }
        for edge in &mut arena.ordered_graph.edges {
            edge.target_arrow = false;
        }
        let positions = |arena: &GraphArena| {
            arena
                .node_state
                .iter()
                .map(|state| state.top_left)
                .collect::<Vec<_>>()
        };
        let before = positions(&arena);
        let polls = Cell::new(0);
        let cancel = || {
            polls.set(polls.get() + 1);
            (polls.get() == 165).then_some(CancelReason::Cancelled)
        };
        let cancellation = Cancellation::Poll(&cancel);
        let mut work = WorkGuard::new(cancellation, "Equidistance", 1_000_000_000).unwrap();
        let mut reach = None;
        let result =
            arena.source_equidistance_observed(view, cancellation, &mut work, |_, observed| {
                reach = observed
            });
        assert_eq!(result, Err(Error::Cancelled));
        assert_eq!(polls.get(), 165);
        assert_eq!(reach, Some(64));
        assert_eq!(positions(&arena), before);
        assert_eq!(work.used(), 0);
    }
}
