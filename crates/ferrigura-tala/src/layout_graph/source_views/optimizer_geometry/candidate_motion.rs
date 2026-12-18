// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{candidate_movement,optimizer_move_scratch}.go.

use super::*;
use crate::fast_hash::FastHashSet;
use std::collections::HashMap;

type NullableChildRows = [Option<Vec<Option<usize>>>; 3];

/// Nullable source child rows are projected only at the descendant scan.
/// Ordinary arena views keep ordered, nonnullable node handles.
#[derive(Default)]
pub(super) struct MovementChildRows(HashMap<(ViewId, usize), NullableChildRows>);

impl MovementChildRows {
    pub(super) fn insert_container(
        &mut self,
        view: ViewId,
        node: usize,
        children: Vec<Option<usize>>,
    ) {
        self.0.entry((view, node)).or_default()[2] = Some(children);
    }
}

enum ChildRows<'a> {
    Arena(&'a [usize]),
    Source(&'a [Option<usize>]),
}

impl ChildRows<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Arena(nodes) => nodes.len(),
            Self::Source(nodes) => nodes.len(),
        }
    }

    fn get(&self, index: usize) -> Option<usize> {
        match self {
            Self::Arena(nodes) => Some(nodes[index]),
            Self::Source(nodes) => nodes[index],
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PositionSnapshot {
    pub(super) node: usize,
    pub(super) origin: Option<Point>,
    pub(super) identity: u64,
    shared_top_left: Option<(usize, u64)>,
}

impl PositionSnapshot {
    fn capture(arena: &GraphArena, node: usize) -> Self {
        let state = &arena.node_state[node];
        Self {
            node,
            origin: state.top_left,
            identity: state.position_identity,
            shared_top_left: state.shared_top_left,
        }
    }

    fn alias(self) -> Option<usize> {
        self.shared_top_left
            .filter(|&(_, revision)| self.origin.is_some() && revision == self.identity)
            .map(|(handle, _)| handle)
    }

    fn restore(self, arena: &mut GraphArena) {
        let state = &mut arena.node_state[self.node];
        state.top_left = self.origin;
        state.position_identity = self.identity;
        state.shared_top_left = self.shared_top_left;
        if let Some((point, alias)) = self.origin.zip(self.alias()) {
            arena.publish_shared_position(alias, point);
        }
    }
}

#[derive(Default)]
pub(super) struct DescendantScratch {
    seen: FastHashSet<usize>,
    pending: Vec<usize>,
    descendants: Vec<usize>,
    source_children: MovementChildRows,
}

impl DescendantScratch {
    pub(super) fn collect(
        &mut self,
        arena: &GraphArena,
        node: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<&[usize], GuardedOptimizerError> {
        let view = arena.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        self.pending.clear();
        self.descendants.clear();
        if self.source_children.0.is_empty() {
            let lists = arena.optimizer_child_lists(view, node);
            if lists[0].is_empty() && lists[1].is_empty() && lists[2].is_empty() {
                return Ok(&self.descendants);
            }
        }
        self.seen.clear();
        self.seen.insert(node);
        self.push_children(arena, view, node, work)?;
        while !self.pending.is_empty() {
            work.step().map_err(OptimizationError::into_layout_error)?;
            let next = self.pending.pop().expect("checked descendant stack");
            self.descendants.push(next);
            self.push_children(arena, view, next, work)?;
        }
        Ok(&self.descendants)
    }

    fn push_children(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        node: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let source = (!self.source_children.0.is_empty())
            .then(|| self.source_children.0.get(&(view, node)))
            .flatten();
        for (kind, children) in arena
            .optimizer_child_lists(view, node)
            .into_iter()
            .enumerate()
        {
            let children = source
                .and_then(|rows| rows[kind].as_deref())
                .map_or(ChildRows::Arena(children), ChildRows::Source);
            if children.len() > MAX_NODES {
                return Err(Error::WorkLimit.into());
            }
            for index in (0..children.len()).rev() {
                work.step().map_err(OptimizationError::into_layout_error)?;
                let child = children
                    .get(index)
                    .ok_or(MovementInputError::NilDescendant)?;
                if child >= arena.node_state.len() {
                    return Err(Error::InvalidGraph.into());
                }
                if self.seen.contains(&child) {
                    continue;
                }
                if self.seen.len() >= MAX_NODES {
                    return Err(Error::WorkLimit.into());
                }
                self.seen.insert(child);
                self.pending.push(child);
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn into_descendants(self) -> Vec<usize> {
        self.descendants
    }
}

#[derive(Default)]
pub(in crate::layout_graph::source_views) struct OptimizerCandidateMovement {
    positions: Vec<PositionSnapshot>,
    descendants: DescendantScratch,
    descendant_work: u64,
}

impl OptimizerCandidateMovement {
    pub(super) fn set_source_children(&mut self, rows: MovementChildRows) {
        self.descendants.source_children = rows;
    }

    #[cfg(test)]
    pub(super) fn captured(&self) -> (&[PositionSnapshot], u64) {
        (&self.positions, self.descendant_work)
    }

    pub(in crate::layout_graph::source_views) fn capture(
        &mut self,
        arena: &GraphArena,
        slot: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        self.positions.clear();
        let before = work.used();
        let descendants = if arena.optimizer_leaf(slot) {
            &[][..]
        } else {
            self.descendants.collect(arena, slot, work)?
        };
        self.descendant_work = work.used() - before;
        for node in std::iter::once(slot).chain(descendants.iter().copied()) {
            work.step()?;
            self.positions.push(PositionSnapshot::capture(arena, node));
        }
        Ok(())
    }

    pub(super) fn descendants_outside(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        slot: usize,
    ) -> bool {
        let mut unchecked = OptimizationWorkGuard::uncancellable("descendant scan", u64::MAX);
        self.descendants
            .collect(arena, slot, &mut unchecked)
            .is_ok()
            && arena
                .view(view)
                .nodes
                .iter()
                .all(|node| *node == slot || !self.descendants.seen.contains(node))
    }

    pub(in crate::layout_graph::source_views) fn move_abs(
        &self,
        arena: &mut GraphArena,
        target: Point,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let root = self.positions[0].node;
        let current = arena.node_state[root]
            .top_left
            .ok_or(MovementInputError::UnpositionedNode)?;
        if current == target {
            work.step()?;
            return Ok(());
        }
        for _ in 0..self.descendant_work {
            work.step()?;
        }
        for child in &self.positions[1..] {
            work.step()?;
            if arena.node_state[child.node].top_left.is_none() {
                return Err(MovementInputError::UnpositionedDescendant.into());
            }
        }
        let delta = Point {
            x: target.x - current.x,
            y: target.y - current.y,
        };
        arena.translate_optimizer_node(root, delta);
        for child in &self.positions[1..] {
            work.step()?;
            arena.translate_optimizer_node(child.node, delta);
        }
        Ok(())
    }

    pub(super) fn exact(&self, arena: &GraphArena) -> bool {
        let bits = |point: Point| [point.x.to_bits(), point.y.to_bits()];
        self.positions.iter().all(|position| {
            let state = &arena.node_state[position.node];
            state.position_identity == position.identity
                && state.position_alias() == position.alias()
                && state.top_left.map(bits) == position.origin.map(bits)
        })
    }

    pub(in crate::layout_graph::source_views) fn restore(&self, arena: &mut GraphArena) {
        for &position in &self.positions {
            position.restore(arena);
        }
    }
}

#[derive(Default)]
pub(in crate::layout_graph::source_views) struct OptimizerMoveScratch {
    descendants: DescendantScratch,
    capture_seen: HashSet<usize>,
    moved: Vec<PositionSnapshot>,
    swapped: Vec<PositionSnapshot>,
}

impl OptimizerMoveScratch {
    pub(super) fn set_source_children(&mut self, rows: MovementChildRows) {
        self.descendants.source_children = rows;
    }

    #[cfg(test)]
    pub(super) fn collect_descendants(
        &mut self,
        arena: &GraphArena,
        node: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<&[usize], GuardedOptimizerError> {
        self.descendants.collect(arena, node, work)
    }

    #[cfg(test)]
    pub(super) fn captured(&self) -> &[PositionSnapshot] {
        &self.swapped
    }

    pub(super) fn move_abs(
        &mut self,
        arena: &mut GraphArena,
        node: usize,
        target: Point,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let state = arena.node_state.get(node).ok_or(Error::InvalidGraph)?;
        let current = state.top_left.ok_or(MovementInputError::UnpositionedNode)?;
        if current == target {
            return Ok(work.step().map_err(OptimizationError::into_layout_error)?);
        }
        let view = state.graph.ok_or(Error::InvalidGraph)?;
        let delta = Point {
            x: target.x - current.x,
            y: target.y - current.y,
        };
        if !state.is_container
            && !state.is_cluster_vessel
            && !arena.sequences(view).contains_key(&node)
        {
            arena.translate_optimizer_node(node, delta);
            return Ok(());
        }

        let descendants = self.descendants.collect(arena, node, work)?;
        self.moved.clear();
        self.moved.push(PositionSnapshot::capture(arena, node));
        for &child in descendants {
            work.step().map_err(OptimizationError::into_layout_error)?;
            if arena.node_state[child].top_left.is_none() {
                return Err(MovementInputError::UnpositionedDescendant.into());
            }
            self.moved.push(PositionSnapshot::capture(arena, child));
        }

        let mutation = catch_unwind(AssertUnwindSafe(|| {
            arena.translate_optimizer_node(node, delta);
            for &child in descendants {
                work.step().map_err(OptimizationError::into_layout_error)?;
                arena.translate_optimizer_node(child, delta);
            }
            Ok(())
        }));
        if !matches!(mutation, Ok(Ok(()))) {
            for &position in &self.moved {
                position.restore(arena);
            }
        }
        match mutation {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    pub(super) fn capture_positions(
        &mut self,
        arena: &GraphArena,
        roots: &[usize],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        self.swapped.clear();
        if roots.len() <= 2 && roots.iter().all(|&node| arena.optimizer_leaf(node)) {
            for &node in roots {
                if self.swapped.first().is_some_and(|saved| saved.node == node) {
                    continue;
                }
                work.step()?;
                self.swapped.push(PositionSnapshot::capture(arena, node));
            }
        } else {
            self.capture_seen.clear();
            for &node in roots {
                let descendants = self.descendants.collect(arena, node, work)?;
                for slot in std::iter::once(node).chain(descendants.iter().copied()) {
                    if self.capture_seen.contains(&slot) {
                        continue;
                    }
                    if self.capture_seen.len() >= MAX_NODES {
                        return Err(Error::WorkLimit.into());
                    }
                    work.step()?;
                    self.capture_seen.insert(slot);
                    self.swapped.push(PositionSnapshot::capture(arena, slot));
                }
            }
        }
        Ok(())
    }

    pub(super) fn swap(
        &mut self,
        arena: &mut GraphArena,
        pair: [usize; 2],
        work: &mut OptimizationWorkGuard<'_>,
        speculative: bool,
        then: impl FnOnce(
            &mut GraphArena,
            &mut OptimizationWorkGuard<'_>,
        ) -> Result<(), GuardedOptimizerError>,
    ) -> Result<(), GuardedOptimizerError> {
        let before = work.used();
        if !speculative {
            arena.optimizer_swap_origins(pair)?;
        }
        self.capture_positions(arena, &pair, work)?;
        let capture_work = work.used() - before;
        let trial = catch_unwind(AssertUnwindSafe(|| {
            let [first, second] = arena.optimizer_swap_origins(pair)?;
            if speculative {
                for _ in 0..capture_work {
                    work.step()?;
                }
            }
            self.move_abs(arena, pair[0], second, work)?;
            self.move_abs(arena, pair[1], first, work)?;
            then(arena, work)
        }));
        if speculative || !matches!(trial, Ok(Ok(()))) {
            for &position in &self.swapped {
                position.restore(arena);
            }
        }
        match trial {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }
}

impl GraphArena {
    pub(in crate::layout_graph::source_views) fn optimizer_swap_positions(
        &mut self,
        pair: [usize; 2],
        work: &mut OptimizationWorkGuard<'_>,
        speculative: bool,
        then: impl FnOnce(
            &mut GraphArena,
            &mut OptimizationWorkGuard<'_>,
        ) -> Result<(), GuardedOptimizerError>,
    ) -> Result<(), GuardedOptimizerError> {
        OptimizerMoveScratch::default().swap(self, pair, work, speculative, then)
    }

    fn optimizer_swap_origins(&self, pair: [usize; 2]) -> Result<[Point; 2], MovementInputError> {
        Ok([
            self.node_state[pair[0]]
                .top_left
                .ok_or(MovementInputError::UnpositionedSwap)?,
            self.node_state[pair[1]]
                .top_left
                .ok_or(MovementInputError::UnpositionedSwap)?,
        ])
    }

    pub(super) fn optimizer_leaf(&self, node: usize) -> bool {
        let state = &self.node_state[node];
        state.graph.is_some_and(|view| {
            !state.is_container
                && !state.is_cluster_vessel
                && !self.sequences(view).contains_key(&node)
        })
    }
}

#[cfg(test)]
mod tests;
