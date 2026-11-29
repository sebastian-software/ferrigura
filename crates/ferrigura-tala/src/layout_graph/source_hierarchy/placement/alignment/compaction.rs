// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/brandes_kopf.go.

use super::{
    Alignment, AlignmentSlot, Cancellation, Error, PlacementGraph, WorkGuard, finish, guard, step,
};

const SIBLING_SPACING: f64 = 60.0;
const DUMMY_SPACING: f64 = 50.0;

impl Alignment {
    pub(super) fn compact(
        &mut self,
        graph: &PlacementGraph,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let mut work = guard(cancellation, "HorizontalCompaction")?;
        for index in 0..self.order.len() {
            step(&mut work)?;
            let slot = self.order[index];
            if self.nodes[slot].root == slot {
                self.place_block(graph, slot, &mut work)?;
            }
        }

        let mut boundaries = vec![Vec::new(); self.nodes.len()];
        for &slot in &self.order {
            step(&mut work)?;
            let root = self.nodes[slot].root;
            self.nodes[slot].x = self.nodes[root].x;
            let sink = self.nodes[root].sink;
            if let Some(previous) = self.nodes[slot].previous
                && self.nodes[self.nodes[previous].root].sink != sink
            {
                boundaries[sink].push(slot);
            }
        }
        let leftwards = self.orientation.left_to_right;
        for &sink in &self.order {
            step(&mut work)?;
            if self.nodes[self.nodes[sink].root].sink != sink {
                continue;
            }
            if self.nodes[sink].shift.is_infinite() {
                self.nodes[sink].shift = 0.0;
            }
            for &slot in &boundaries[sink] {
                step(&mut work)?;
                let previous = self.nodes[slot].previous.ok_or(Error::InvalidGraph)?;
                let (prev, current) = (self.nodes[previous].root, self.nodes[slot].root);
                let gap = self.gap(graph, previous, slot);
                let offset = self.nodes[sink].shift + self.nodes[current].x - self.nodes[prev].x;
                let prior_sink = self.nodes[prev].sink;
                let shift = self.nodes[prior_sink].shift;
                self.nodes[prior_sink].shift = if leftwards {
                    shift.min(offset - self.nodes[prev].width - gap)
                } else {
                    shift.max(offset + self.nodes[current].width + gap)
                };
            }
        }
        for &slot in &self.order {
            step(&mut work)?;
            let sink = self.nodes[self.nodes[slot].root].sink;
            self.nodes[slot].x += self.nodes[sink].shift;
        }
        finish(&work)
    }

    pub(super) fn place_block(
        &mut self,
        graph: &PlacementGraph,
        first: AlignmentSlot,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        enum Task {
            Enter(AlignmentSlot),
            Member(AlignmentSlot, AlignmentSlot),
            Resume(AlignmentSlot, AlignmentSlot, AlignmentSlot),
        }
        let mut pending = vec![Task::Enter(first)];
        while let Some(task) = pending.pop() {
            match task {
                Task::Enter(root) => {
                    step(work)?;
                    if self.nodes[root].x.is_infinite() {
                        self.nodes[root].x = 0.0;
                        pending.push(Task::Member(root, root));
                    }
                }
                Task::Member(root, slot) => {
                    step(work)?;
                    if let Some(previous) = self.nodes[slot].previous {
                        pending.push(Task::Resume(root, slot, previous));
                        pending.push(Task::Enter(self.nodes[previous].root));
                    } else {
                        let next = self.nodes[slot].aligned;
                        if next != root {
                            pending.push(Task::Member(root, next));
                        }
                    }
                }
                Task::Resume(root, slot, previous) => {
                    let prev = self.nodes[previous].root;
                    if self.nodes[root].sink == root {
                        self.nodes[root].sink = self.nodes[prev].sink;
                    }
                    if self.nodes[root].sink == self.nodes[prev].sink {
                        let delta = self.gap(graph, previous, slot);
                        let x = self.nodes[root].x;
                        self.nodes[root].x = if self.orientation.left_to_right {
                            x.max(self.nodes[prev].x + self.nodes[prev].width + delta)
                        } else {
                            x.min(self.nodes[prev].x - self.nodes[root].width - delta)
                        };
                    }
                    let next = self.nodes[slot].aligned;
                    if next != root {
                        pending.push(Task::Member(root, next));
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn gap(
        &self,
        graph: &PlacementGraph,
        previous: AlignmentSlot,
        current: AlignmentSlot,
    ) -> f64 {
        let gap = if graph.is_dummy(self.nodes[previous].node)
            || graph.is_dummy(self.nodes[current].node)
        {
            DUMMY_SPACING
        } else {
            SIBLING_SPACING
        };
        let prev = &self.nodes[self.nodes[previous].root];
        let current = &self.nodes[self.nodes[current].root];
        let side = usize::from(self.orientation.left_to_right);
        gap + (prev.padding[side] + current.padding[1 - side])
    }
}
