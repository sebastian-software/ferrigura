// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{candidate_movement,optimizer_move_scratch}.go.

use super::*;

#[derive(Clone, Copy)]
struct PositionSnapshot {
    node: usize,
    origin: Option<Point>,
    identity: u64,
}

impl PositionSnapshot {
    fn capture(arena: &GraphArena, node: usize) -> Self {
        let state = &arena.node_state[node];
        Self {
            node,
            origin: state.top_left,
            identity: state.position_identity,
        }
    }

    fn restore(self, arena: &mut GraphArena) {
        let state = &mut arena.node_state[self.node];
        state.top_left = self.origin;
        state.position_identity = self.identity;
    }
}

#[derive(Default)]
pub(in crate::layout_graph::source_views) struct OptimizerCandidateMovement {
    positions: Vec<PositionSnapshot>,
    descendant_work: u64,
}

impl OptimizerCandidateMovement {
    pub(in crate::layout_graph::source_views) fn capture(
        &mut self,
        arena: &GraphArena,
        slot: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        self.positions.clear();
        let before = work.used();
        let descendants = if arena.optimizer_leaf(slot) {
            Vec::new()
        } else {
            arena.optimizer_descendants(slot, work)?
        };
        self.descendant_work = work.used() - before;
        for node in std::iter::once(slot).chain(descendants) {
            work.step()?;
            self.positions.push(PositionSnapshot::capture(arena, node));
        }
        Ok(())
    }

    pub(in crate::layout_graph::source_views) fn move_abs(
        &self,
        arena: &mut GraphArena,
        target: Point,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let root = self.positions[0].node;
        let current = arena.node_state[root].top_left.ok_or(Error::InvalidGraph)?;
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
                return Err(Error::InvalidGraph.into());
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
                && state.top_left.map(bits) == position.origin.map(bits)
        })
    }

    pub(in crate::layout_graph::source_views) fn restore(&self, arena: &mut GraphArena) {
        for &position in &self.positions {
            position.restore(arena);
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
        let before = work.used();
        if !speculative {
            self.optimizer_swap_origins(pair)?;
        }
        let mut positions = Vec::with_capacity(2);
        if pair.iter().all(|&node| self.optimizer_leaf(node)) {
            for node in [Some(pair[0]), (pair[1] != pair[0]).then_some(pair[1])]
                .into_iter()
                .flatten()
            {
                work.step()?;
                positions.push(PositionSnapshot::capture(self, node));
            }
        } else {
            let mut seen = HashSet::new();
            for node in pair {
                let descendants = self.optimizer_descendants(node, work)?;
                for slot in std::iter::once(node).chain(descendants) {
                    if seen.contains(&slot) {
                        continue;
                    }
                    if seen.len() >= MAX_NODES {
                        return Err(Error::WorkLimit.into());
                    }
                    work.step()?;
                    seen.insert(slot);
                    positions.push(PositionSnapshot::capture(self, slot));
                }
            }
        }
        let capture_work = work.used() - before;
        let trial = catch_unwind(AssertUnwindSafe(|| {
            let [first, second] = self.optimizer_swap_origins(pair)?;
            if speculative {
                for _ in 0..capture_work {
                    work.step()?;
                }
            }
            self.optimizer_move_node_abs(pair[0], second, work)?;
            self.optimizer_move_node_abs(pair[1], first, work)?;
            then(self, work)
        }));
        if speculative || !matches!(trial, Ok(Ok(()))) {
            for position in positions {
                position.restore(self);
            }
        }
        match trial {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn optimizer_swap_origins(&self, pair: [usize; 2]) -> Result<[Point; 2], Error> {
        Ok([
            self.node_state[pair[0]]
                .top_left
                .ok_or(Error::InvalidGraph)?,
            self.node_state[pair[1]]
                .top_left
                .ok_or(Error::InvalidGraph)?,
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
