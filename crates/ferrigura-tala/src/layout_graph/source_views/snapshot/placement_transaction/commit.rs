// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{transaction,graph,work_batch}.go.

use crate::layout_graph::{scratch::ScratchLease, source_views::ancestry::DescendantScratch};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{
    Box, ExceptionIndex, ExistingOverlaps, GraphArena, MAX_OVERLAP_REFERENCES,
    PlacementTransaction, ViewId, WorkGuard, boxes_overlap, charge, finish, finite, step,
};
use crate::limits::Cancellation;
use crate::{Error, Point};

const MAX_SAFE_GAP: f64 = 500.0;
const POLL_STRIDE: u32 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlacementCandidate {
    Accepted,
    Rejected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CandidateRejection {
    Invalid,
    NonImproving,
}

impl fmt::Display for CandidateRejection {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Invalid => "invalid layout candidate",
            Self::NonImproving => "layout candidate did not improve",
        })
    }
}

impl std::error::Error for CandidateRejection {}

pub(super) fn is_candidate_rejection(
    mut error: Option<&(dyn std::error::Error + 'static)>,
) -> bool {
    while let Some(cause) = error {
        if cause.downcast_ref::<CandidateRejection>().is_some() {
            return true;
        }
        error = cause.source();
    }
    false
}

#[derive(Debug)]
pub(crate) enum PlacementOperationError {
    Request(Error),
    Rejection(CandidateRejection),
}

impl From<Error> for PlacementOperationError {
    fn from(error: Error) -> Self {
        Self::Request(error)
    }
}

impl From<CandidateRejection> for PlacementOperationError {
    fn from(reason: CandidateRejection) -> Self {
        Self::Rejection(reason)
    }
}

impl fmt::Display for PlacementOperationError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request(error) => error.fmt(out),
            Self::Rejection(reason) => reason.fmt(out),
        }
    }
}

impl std::error::Error for PlacementOperationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Request(error) => Some(error),
            Self::Rejection(reason) => Some(reason),
        }
    }
}

impl PlacementTransaction {
    /// Runs one source placement operation. Source overlap exemptions survive
    /// accepted candidates and remain tied to this transaction's initial boxes.
    pub(crate) fn commit(
        &mut self,
        arena: &mut GraphArena,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
        operation: impl FnOnce(&mut GraphArena, &mut WorkGuard<'_>) -> Result<PlacementCandidate, Error>,
    ) -> Result<PlacementCandidate, Error> {
        self.commit_operations(
            arena,
            cancellation,
            work,
            [
                |arena: &mut GraphArena, work: &mut WorkGuard<'_>| match operation(arena, work)? {
                    PlacementCandidate::Accepted => Ok(()),
                    PlacementCandidate::Rejected => Err(CandidateRejection::Invalid.into()),
                },
            ],
        )
    }

    pub(crate) fn commit_operations<F>(
        &mut self,
        arena: &mut GraphArena,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
        operations: impl IntoIterator<Item = F>,
    ) -> Result<PlacementCandidate, Error>
    where
        F: FnOnce(&mut GraphArena, &mut WorkGuard<'_>) -> Result<(), PlacementOperationError>,
    {
        self.commit_operations_with(
            arena,
            cancellation,
            work,
            operations,
            |_, arena, work, operation| operation(arena, work),
        )
    }

    pub(super) fn commit_operations_with<F>(
        &mut self,
        arena: &mut GraphArena,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
        operations: impl IntoIterator<Item = F>,
        run: impl FnMut(
            &mut Self,
            &mut GraphArena,
            &mut WorkGuard<'_>,
            F,
        ) -> Result<(), PlacementOperationError>,
    ) -> Result<PlacementCandidate, Error> {
        let observed = catch_unwind(AssertUnwindSafe(|| {
            self.try_candidate(arena, cancellation, work, operations, run)
        }));
        match observed {
            Ok(Ok(())) => Ok(PlacementCandidate::Accepted),
            Ok(Err(error)) => {
                self.rollback(arena);
                if is_candidate_rejection(Some(&error)) {
                    Ok(PlacementCandidate::Rejected)
                } else {
                    match error {
                        PlacementOperationError::Request(error) => Err(error),
                        PlacementOperationError::Rejection(_) => unreachable!("classified above"),
                    }
                }
            }
            Err(payload) => {
                self.rollback(arena);
                resume_unwind(payload)
            }
        }
    }

    fn try_candidate<F>(
        &mut self,
        arena: &mut GraphArena,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
        operations: impl IntoIterator<Item = F>,
        mut run: impl FnMut(
            &mut Self,
            &mut GraphArena,
            &mut WorkGuard<'_>,
            F,
        ) -> Result<(), PlacementOperationError>,
    ) -> Result<(), PlacementOperationError> {
        finish(work)?;
        let mut poll = ContextPoll {
            cancellation,
            total: 0,
        };
        poll.check()?;
        let mut staged_routes = None;
        for operation in operations {
            step(work)?;
            poll.check()?;
            if staged_routes.is_none()
                && let Some(routes) = &self.routes
            {
                staged_routes = Some(routes.stage(arena));
            }
            run(self, arena, work, operation)?;
            poll.check()?;
            if self.options.affect_containers
                && self.check_operation_containers(arena, &mut poll, work)?
            {
                return Err(CandidateRejection::Invalid.into());
            }
            arena.sync_transaction_groups(self.view)?;
            poll.check()?;
        }

        let nodes = &arena.view(self.view).nodes;
        let dirty = self.dirty_nodes(arena, nodes, &mut poll, work)?;
        let fixed = self.fixed_origins(arena, nodes, &mut poll, work)?;
        if self.structurally_bad(arena, nodes, &fixed, &mut poll, work)? {
            return Err(CandidateRejection::Invalid.into());
        }

        let near = post_state_candidates(
            arena,
            nodes,
            dirty.as_deref(),
            &mut self.exceptions,
            &mut poll,
            work,
        )?;
        let mut batch = Batch::new(work);
        for (index, candidates) in near.iter().enumerate().filter(|(_, list)| !list.is_empty()) {
            batch.step();
            if let Err(error) = poll.err() {
                return batch.flush_result(Err(error)).map_err(Into::into);
            }
            if self.has_bad_overlap(arena, nodes, index, candidates, &mut batch)? {
                return Err(CandidateRejection::Invalid.into());
            }
        }
        batch.flush()?;
        let original_dirty = dirty.map(|dirty| {
            nodes
                .iter()
                .copied()
                .zip(dirty)
                .filter_map(|(node, dirty)| dirty.then_some(node))
                .collect()
        });
        if self
            .existing
            .regressed(arena, original_dirty.as_ref(), &mut poll, &mut batch)?
        {
            return Err(CandidateRejection::Invalid.into());
        }
        batch.flush()?;
        poll.check()?;
        finish(work)?;
        if let Some((routes, staged)) = self.routes.as_ref().zip(staged_routes) {
            routes.commit(arena, staged);
        }
        Ok(())
    }

    fn check_operation_containers(
        &mut self,
        arena: &mut GraphArena,
        poll: &mut ContextPoll<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let mut memo = self.memo.take();
        // A nested operation can use the memo between container passes. During
        // a pass it is held locally so immutable transaction checks can share
        // the captured overlap and geometry state.
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.apply_container_checks(arena, poll, work, memo.as_mut())
        }));
        self.memo = memo;
        match result {
            Ok(checked) => checked,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn dirty_nodes(
        &self,
        arena: &GraphArena,
        nodes: &[usize],
        poll: &mut ContextPoll<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<Vec<bool>>, Error> {
        if self.geometry.order.as_slice() != nodes {
            return Ok(None);
        }
        let mut dirty = Vec::with_capacity(nodes.len());
        for (index, &node) in nodes.iter().enumerate() {
            if let Err(error) = poll.err() {
                charge(work, (index + 1) as i64)?;
                return Err(error);
            }
            let body = &arena.ordered_graph.nodes[node];
            let current = arena.node_state[node].top_left;
            dirty.push(self.geometry.body(arena, node).is_none_or(|before| {
                before.origin != current
                    || before.width != body.width
                    || before.height != body.height
            }));
        }
        charge(work, nodes.len() as i64)?;
        finish(work)?;
        Ok(Some(dirty))
    }

    fn fixed_origins(
        &self,
        arena: &GraphArena,
        nodes: &[usize],
        poll: &mut ContextPoll<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<HashMap<Option<usize>, Point>, Error> {
        let mut result = HashMap::new();
        if self.geometry.has_fixed_top_left {
            let mut batch = Batch::new(work);
            for &node in nodes {
                batch.step();
                if let Err(error) = poll.err() {
                    return batch.flush_result(Err(error));
                }
                if let (Some(position), Some(fixed)) = (
                    arena.node_state[node].top_left,
                    arena.ordered_graph.nodes[node].fixed_top_left,
                ) {
                    result.entry(arena.owning_container(node)).or_insert(Point {
                        x: position.x - fixed.x,
                        y: position.y - fixed.y,
                    });
                }
            }
            batch.flush()?;
        }
        finish(work)?;
        Ok(result)
    }

    fn structurally_bad(
        &self,
        arena: &GraphArena,
        nodes: &[usize],
        fixed: &HashMap<Option<usize>, Point>,
        poll: &mut ContextPoll<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let mut batch = Batch::new(work);
        for &node in nodes {
            batch.step();
            if let Err(error) = poll.err() {
                return batch.flush_result(Err(error));
            }
            let Some(area) = arena.node_box(node)? else {
                continue;
            };
            let owner = arena.owning_container(node);
            if self.bad_structure(arena, node, area, fixed.get(&owner).copied(), &mut batch)? {
                return batch.flush_result(Ok(true));
            }
        }
        batch.flush_result(Ok(false))
    }

    pub(super) fn bad_structure(
        &self,
        arena: &GraphArena,
        node: usize,
        area: Box,
        fixed: Option<Point>,
        batch: &mut Batch<'_, '_>,
    ) -> Result<bool, Error> {
        batch.step();
        if arena.node_state[node].cluster.is_some() {
            return Ok(false);
        }
        let owner = arena.owning_container(node);
        if !self.options.ignore_container_escape {
            if let Some(owner) = owner
                && let Some(frame) = arena.node_box(owner)?
                && !surrounds(frame, area)
            {
                return Ok(true);
            }
            if arena.node_state[node].is_container {
                for &child in arena
                    .containers(self.view)
                    .get(&Some(node))
                    .into_iter()
                    .flatten()
                {
                    batch.step();
                    let Some(body) = arena.node_box(child)? else {
                        return batch.flush_result(Err(Error::InvalidGraph));
                    };
                    if !surrounds(area, body) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(
            fixed.is_some_and(|origin| area.x < origin.x || area.y < origin.y)
                || (arena.ordered_graph.nodes[node].fixed_top_left.is_some()
                    && self
                        .geometry
                        .body(arena, node)
                        .and_then(|body| body.origin)
                        .unwrap_or(Point { x: 0.0, y: 0.0 })
                        != Point {
                            x: area.x,
                            y: area.y,
                        }),
        )
    }

    fn has_bad_overlap(
        &self,
        arena: &GraphArena,
        nodes: &[usize],
        index: usize,
        candidates: &[usize],
        batch: &mut Batch<'_, '_>,
    ) -> Result<bool, Error> {
        let node = nodes[index];
        let Some(area) = arena.node_box(node)? else {
            return batch.flush_result(Ok(false));
        };
        let state = &arena.node_state[node];
        if state.cluster.is_some() {
            return batch.flush_result(Ok(false));
        }

        let mut scratch = ScratchLease::<DescendantScratch>::new();
        if state.is_container
            || state.is_cluster_vessel
            || arena.sequences(self.view).contains_key(&node)
        {
            batch.flush()?;
            let units = arena.walk_descendants(self.view, Some(node), true, &mut scratch);
            charge(batch.work, units + scratch.descendants.len() as i64)?;
            finish(batch.work)?;
            scratch.except_descendants();
        }
        if arena.ordered_graph.nodes[node].parent.is_some() || state.sequence.is_some() {
            batch.flush()?;
            let ancestors = ancestors(arena, node, batch.work)?;
            batch.units += ancestors.len() as i64;
            scratch.exceptions.extend(ancestors);
        }

        let exceptions_set = if scratch.exceptions.len() > 16 {
            Some(
                scratch
                    .exceptions
                    .iter()
                    .copied()
                    .collect::<crate::fast_hash::FastHashSet<_>>(),
            )
        } else {
            None
        };
        let existing_near_slots = self
            .existing
            .index
            .get(&node)
            .map(|&index| self.existing.near[index].as_slice());
        let existing_near_set = existing_near_slots.and_then(|slots| {
            (slots.len() > 16).then(|| {
                slots
                    .iter()
                    .map(|&slot| self.existing.nodes[slot])
                    .collect::<crate::fast_hash::FastHashSet<_>>()
            })
        });
        let mut cached_node_spacing = None;
        for (position, &other_index) in candidates.iter().enumerate() {
            let other = nodes[other_index];
            let indexed = self
                .exceptions
                .order
                .get(other_index)
                .is_some_and(|&indexed| {
                    indexed != node
                        && self.geometry.body(arena, indexed).is_some()
                        && match &exceptions_set {
                            Some(set) => set.contains(&indexed),
                            None => scratch.exceptions.contains(&indexed),
                        }
                });
            let is_existing_near = match (&existing_near_set, existing_near_slots) {
                (Some(set), _) => set.contains(&other),
                (None, Some(slots)) => slots.iter().any(|&slot| self.existing.nodes[slot] == other),
                (None, None) => false,
            };
            if indexed || is_existing_near || node == other {
                continue;
            }
            let Some(other_area) = arena.node_box(other)? else {
                continue;
            };
            if !may_interact(area, other_area) {
                continue;
            }
            let mut units = 0;
            let node_spacing =
                cached_node_spacing.get_or_insert_with(|| arena.source_node_spacing(node));
            let delta = arena.node_gap_counted_with(
                node,
                node_spacing,
                area,
                other,
                Some(other_area),
                &mut units,
            );
            batch.units += units;
            let delta = match delta {
                Ok(delta) => delta as f64,
                Err(error) => {
                    batch.units += (position + 1) as i64;
                    return batch.flush_result(Err(error));
                }
            };
            if area.x < other_area.right() + delta
                && area.right() + delta > other_area.x
                && area.y < other_area.bottom() + delta
                && area.bottom() + delta > other_area.y
            {
                batch.units += (position + 1) as i64;
                return batch.flush_result(Ok(true));
            }
        }
        batch.units += candidates.len() as i64;
        batch.flush()?;
        finish(batch.work)?;
        Ok(false)
    }
}

impl ExistingOverlaps {
    fn regressed(
        &self,
        arena: &GraphArena,
        dirty: Option<&HashSet<usize>>,
        poll: &mut ContextPoll<'_>,
        batch: &mut Batch<'_, '_>,
    ) -> Result<bool, Error> {
        if !poll.is_signal() {
            return self.regressed_stepped(arena, dirty, poll, batch);
        }

        let mut regression = false;
        let mut units = self.near.iter().filter(|row| !row.is_empty()).count();
        for (i, row) in self.near.iter().enumerate() {
            if row.is_empty() || dirty.is_some_and(|dirty| !dirty.contains(&self.nodes[i])) {
                continue;
            }
            let exact_row = self.exact[i].as_slice();
            let exact_set = (exact_row.len() > 16).then(|| {
                exact_row
                    .iter()
                    .copied()
                    .collect::<crate::fast_hash::FastHashSet<_>>()
            });
            for &j in row {
                // The reverse pair is counted here only when its endpoint
                // is unchanged and therefore omitted from the dirty scan.
                units +=
                    1 + usize::from(dirty.is_some_and(|dirty| !dirty.contains(&self.nodes[j])));
                let is_exact = match &exact_set {
                    Some(set) => set.contains(&j),
                    None => exact_row.contains(&j),
                };
                if !is_exact && self.exact_pair_overlaps(arena, i, j)? {
                    regression = true;
                }
            }
        }
        if regression {
            return self.regressed_stepped(arena, dirty, poll, batch);
        }
        batch.units += units as i64;
        if let Err(error) = poll.skip(units) {
            return batch.flush_result(Err(error));
        }
        Ok(false)
    }

    fn regressed_stepped(
        &self,
        arena: &GraphArena,
        dirty: Option<&HashSet<usize>>,
        poll: &mut ContextPoll<'_>,
        batch: &mut Batch<'_, '_>,
    ) -> Result<bool, Error> {
        for (i, row) in self.near.iter().enumerate() {
            if row.is_empty() {
                continue;
            }
            batch.step();
            if let Err(error) = poll.err() {
                return batch.flush_result(Err(error));
            }
            let first = self.nodes[i];
            let exact_row = self.exact[i].as_slice();
            let exact_set = (exact_row.len() > 16).then(|| {
                exact_row
                    .iter()
                    .copied()
                    .collect::<crate::fast_hash::FastHashSet<_>>()
            });
            for &j in row {
                let second = self.nodes[j];
                if dirty.is_some_and(|dirty| !dirty.contains(&first) && !dirty.contains(&second)) {
                    continue;
                }
                batch.step();
                if let Err(error) = poll.err() {
                    return batch.flush_result(Err(error));
                }
                let is_exact = match &exact_set {
                    Some(set) => set.contains(&j),
                    None => exact_row.contains(&j),
                };
                if !is_exact && self.exact_pair_overlaps(arena, i, j)? {
                    return batch.flush_result(Ok(true));
                }
            }
        }
        Ok(false)
    }

    fn exact_pair_overlaps(&self, arena: &GraphArena, i: usize, j: usize) -> Result<bool, Error> {
        Ok(arena
            .node_box(self.nodes[i])?
            .zip(arena.node_box(self.nodes[j])?)
            .is_some_and(|(a, b)| boxes_overlap(a, b, 0.0)))
    }
}

pub(super) fn ancestors(
    arena: &GraphArena,
    node: usize,
    work: &mut WorkGuard<'_>,
) -> Result<Vec<usize>, Error> {
    let mut path = Vec::new();
    let mut seen: Option<crate::fast_hash::FastHashSet<usize>> = None;
    let mut units = 1;
    let mut ancestor = arena.ancestry_parent(node);
    while let Some(current) = ancestor {
        units += 1;
        let duplicate = if let Some(set) = seen.as_mut() {
            !set.insert(current)
        } else if current == node || path.contains(&current) {
            true
        } else {
            if path.len() == 16 {
                let mut set =
                    HashSet::with_capacity_and_hasher(32, crate::fast_hash::FastBuildHasher);
                set.insert(node);
                set.extend(path.iter().copied());
                set.insert(current);
                seen = Some(set);
            }
            false
        };
        if duplicate || path.len() + 2 > crate::layout_graph::MAX_NODES {
            charge(work, units)?;
            return Err(Error::InvalidGraph);
        }
        path.push(current);
        ancestor = arena.ancestry_parent(current);
    }
    charge(work, units)?;
    finish(work)?;
    Ok(path)
}

fn surrounds(frame: Box, body: Box) -> bool {
    frame.x < body.x
        && frame.right() > body.right()
        && frame.y < body.y
        && frame.bottom() > body.bottom()
}

pub(super) fn may_interact(first: Box, second: Box) -> bool {
    !(first.x > second.right() + MAX_SAFE_GAP
        || first.right() + MAX_SAFE_GAP < second.x
        || first.y > second.bottom() + MAX_SAFE_GAP
        || first.bottom() + MAX_SAFE_GAP < second.y)
}

fn post_state_candidates(
    arena: &GraphArena,
    nodes: &[usize],
    dirty: Option<&[bool]>,
    exceptions: &mut ExceptionIndex,
    poll: &mut ContextPoll<'_>,
    work: &mut WorkGuard<'_>,
) -> Result<Vec<Vec<usize>>, Error> {
    if nodes.len() > crate::layout_graph::MAX_NODES {
        return Err(Error::WorkLimit);
    }
    if dirty.is_none() || !exceptions.ready {
        exceptions.order.clear();
        exceptions.order.extend_from_slice(nodes);
    }
    let mut batch = Batch::new(work);
    let mut boxes = Vec::with_capacity(nodes.len());
    let mut invalid = Vec::with_capacity(nodes.len());
    for (index, &node) in nodes.iter().enumerate() {
        if let Err(error) = poll.err() {
            batch.units += (index + 1) as i64;
            return batch.flush_result(Err(error));
        }
        let area = arena.node_box(node)?;
        invalid.push(area.is_some() && !finite(arena, node));
        boxes.push(area);
    }
    batch.units += nodes.len() as i64;
    exceptions.ready = dirty.is_some();
    let mut rows = vec![Vec::new(); nodes.len()];
    let mut references = 0;
    let mut pair = |first: usize, second: usize| -> Result<(), Error> {
        if references > MAX_OVERLAP_REFERENCES - 2 {
            return Err(Error::WorkLimit);
        }
        rows[first].push(second);
        rows[second].push(first);
        references += 2;
        Ok(())
    };

    if let Some(dirty) =
        dirty.filter(|flags| flags.iter().filter(|&&flag| flag).count() * 4 < nodes.len())
    {
        for (first, &flag) in dirty.iter().enumerate() {
            let Some(first_box) = boxes[first].filter(|_| flag) else {
                continue;
            };
            for (second, &other) in nodes.iter().enumerate() {
                if other == nodes[first]
                    || (dirty[second] && second < first)
                    || !boxes[second].is_some_and(|other| may_interact(first_box, other))
                {
                    continue;
                }
                if let Err(error) = pair(first, second) {
                    batch.units += (second + 1) as i64;
                    return batch.flush_result(Err(error));
                }
            }
            batch.units += nodes.len() as i64;
        }
    } else {
        let mut placed: Vec<_> = boxes
            .iter()
            .enumerate()
            .filter_map(|(index, &area)| area.filter(|_| !invalid[index]).map(|area| (index, area)))
            .collect();
        placed.sort_by(|&(a, left), &(b, right)| {
            left.x
                .partial_cmp(&right.x)
                .expect("finite box")
                .then_with(|| {
                    arena.ordered_graph.nodes[nodes[a]]
                        .id
                        .cmp(&arena.ordered_graph.nodes[nodes[b]].id)
                })
                .then_with(|| a.cmp(&b))
        });
        let mut active = Vec::with_capacity(placed.len());
        for (current, area) in placed {
            batch.step();
            let mut kept = 0;
            for index in 0..active.len() {
                batch.step();
                let (other, bounds): (usize, Box) = active[index];
                if bounds.right() + MAX_SAFE_GAP < area.x {
                    continue;
                }
                active[kept] = (other, bounds);
                kept += 1;
                if nodes[other] == nodes[current]
                    || !may_interact(area, bounds)
                    || dirty.is_some_and(|flags| !flags[other] && !flags[current])
                {
                    continue;
                }
                if let Err(error) = pair(other, current) {
                    return batch.flush_result(Err(error));
                }
            }
            active.truncate(kept);
            active.push((current, area));
        }
        for first in 0..nodes.len() {
            for second in first + 1..nodes.len() {
                if (!invalid[first] && !invalid[second])
                    || dirty.is_some_and(|flags| !flags[first] && !flags[second])
                {
                    continue;
                }
                batch.step();
                if nodes[first] != nodes[second]
                    && boxes[first]
                        .zip(boxes[second])
                        .is_some_and(|(a, b)| may_interact(a, b))
                    && let Err(error) = pair(first, second)
                {
                    return batch.flush_result(Err(error));
                }
            }
        }
    }
    for row in &mut rows {
        row.sort_unstable();
    }
    batch.units += rows.len() as i64;
    batch.flush()?;
    finish(batch.work)?;
    Ok(rows)
}

pub(super) struct ContextPoll<'a> {
    cancellation: Cancellation<'a>,
    total: u32,
}

impl ContextPoll<'_> {
    fn check(&self) -> Result<(), Error> {
        if self.cancellation.reason().is_some() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    pub(super) fn is_signal(&self) -> bool {
        matches!(self.cancellation, Cancellation::Signal(_))
    }

    pub(super) fn skip(&mut self, count: usize) -> Result<(), Error> {
        if count == 0 {
            return Ok(());
        }
        let previous = self.total;
        self.total = self.total.wrapping_add(count as u32);
        if count >= POLL_STRIDE as usize || previous / POLL_STRIDE != self.total / POLL_STRIDE {
            self.check()?;
        }
        Ok(())
    }

    pub(super) fn err(&mut self) -> Result<(), Error> {
        if self.is_signal() {
            self.total = self.total.wrapping_add(1);
            if !self.total.is_multiple_of(POLL_STRIDE) {
                return Ok(());
            }
        }
        self.check()
    }
}

pub(super) struct Batch<'a, 'w> {
    pub(super) work: &'a mut WorkGuard<'w>,
    pub(super) units: i64,
}

impl<'a, 'w> Batch<'a, 'w> {
    pub(super) fn new(work: &'a mut WorkGuard<'w>) -> Self {
        Self { work, units: 0 }
    }
    pub(super) fn step(&mut self) {
        self.units += 1;
    }
    pub(super) fn flush(&mut self) -> Result<(), Error> {
        charge(self.work, std::mem::take(&mut self.units))
    }
    pub(super) fn flush_result<T>(&mut self, result: Result<T, Error>) -> Result<T, Error> {
        self.flush()?;
        result
    }
}

#[cfg(test)]
mod overlap_regression_tests;
