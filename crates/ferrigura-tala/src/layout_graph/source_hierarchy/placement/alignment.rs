// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/brandes_kopf.go.

use std::collections::HashSet;

use super::{Body, PlacementGraph, RankSlot};
use crate::Error;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

mod compaction;
mod fitting;
mod vertices;

#[cfg(test)]
mod tests;

type AlignmentSlot = usize;

#[derive(Clone, Copy)]
struct Orientation {
    top_down: bool,
    left_to_right: bool,
}

const ORIENTATIONS: [Orientation; 4] = [
    Orientation {
        top_down: true,
        left_to_right: true,
    },
    Orientation {
        top_down: true,
        left_to_right: false,
    },
    Orientation {
        top_down: false,
        left_to_right: true,
    },
    Orientation {
        top_down: false,
        left_to_right: false,
    },
];

struct AlignmentNode {
    node: RankSlot,
    previous: Option<AlignmentSlot>,
    root: AlignmentSlot,
    aligned: AlignmentSlot,
    sink: AlignmentSlot,
    medians: Vec<AlignmentSlot>,
    x: f64,
    shift: f64,
    width: f64,
    padding: [f64; 2],
}

struct Alignment {
    nodes: Vec<AlignmentNode>,
    order: Vec<AlignmentSlot>,
    orientation: Orientation,
}

impl PlacementGraph {
    pub(super) fn align_hierarchy(
        &mut self,
        arena: &mut GraphArena,
        view: ViewId,
        compact: bool,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let mut work = guard(cancellation, "AlignHierarchy")?;
        let mut conflicts = HashSet::new();
        let mut extents = [[f64::INFINITY, f64::NEG_INFINITY]; 4];
        let mut narrowest = 0;
        let mut min_width = f64::INFINITY;
        let mut positions = vec![None; self.items.len()];
        for (pass, orientation) in ORIENTATIONS.into_iter().enumerate() {
            step(&mut work)?;
            let mut alignment =
                Alignment::create(self, arena, view, orientation, !compact, cancellation)?;
            if pass == 0 {
                conflicts = alignment.conflicts(self, cancellation)?;
            }
            alignment.vertical(self, &conflicts, cancellation)?;
            alignment.compact(self, cancellation)?;
            for &slot in &alignment.order {
                step(&mut work)?;
                let values = &alignment.nodes;
                let node = &values[slot];
                let width = self.body_size(arena, node.node)[0];
                let x = node.x + values[node.root].width / 2.0 - width / 2.0;
                positions[node.node].get_or_insert([0.0; 4])[pass] = x;
                extents[pass][0] = extents[pass][0].min(node.x);
                extents[pass][1] = extents[pass][1].max(node.x + node.width);
            }
            let width = extents[pass][1] - extents[pass][0];
            if width < min_width {
                min_width = width;
                narrowest = pass;
            }
        }

        let mut shifts = [0.0; 4];
        for (pass, orientation) in ORIENTATIONS.into_iter().enumerate() {
            step(&mut work)?;
            let boundary = usize::from(!orientation.left_to_right);
            shifts[pass] = extents[narrowest][boundary] - extents[pass][boundary];
        }
        let mut updates = Vec::new();
        for (node, x) in positions.into_iter().enumerate() {
            let Some(mut x) = x else {
                continue;
            };
            step(&mut work)?;
            for (value, shift) in x.iter_mut().zip(shifts) {
                step(&mut work)?;
                *value += shift;
            }
            updates.push((node, median(&x).round()));
        }
        finish(&work)?;
        for (node, x) in updates {
            let mut origin = self.position(arena, node).ok_or(Error::InvalidGraph)?;
            origin.x = x;
            self.set_position(arena, node, origin)?;
        }
        for level in 0..self.levels.len() {
            let row = self.levels.get(&level).ok_or(Error::InvalidGraph)?.clone();
            self.fit_sibling_frames(arena, view, &row, &mut work)?;
        }
        finish(&work)
    }

    fn is_dummy(&self, slot: RankSlot) -> bool {
        !matches!(self.items[slot].body, Body::Node(_))
    }
}

impl Alignment {
    fn conflicts(
        &self,
        graph: &PlacementGraph,
        cancellation: Cancellation<'_>,
    ) -> Result<HashSet<[RankSlot; 2]>, Error> {
        let mut work = guard(cancellation, "MarkHierarchyConflicts")?;
        let mut conflicts = HashSet::new();
        for forward in [true, false] {
            let mut level = None;
            let mut bound = None;
            for i in 0..self.order.len() {
                step(&mut work)?;
                let index = if forward { i } else { self.order.len() - 1 - i };
                let slot = self.nodes[self.order[index]].node;
                let node = &graph.items[slot];
                if level != Some(node.level) {
                    level = Some(node.level);
                    bound = None;
                }
                for &above in &node.above {
                    step(&mut work)?;
                    let rank = graph.items[above].rank;
                    if graph.is_dummy(slot) && graph.is_dummy(above) {
                        bound = Some(bound.map_or(rank, |old: usize| {
                            if forward {
                                old.max(rank)
                            } else {
                                old.min(rank)
                            }
                        }));
                    } else if bound
                        .is_some_and(|bound| if forward { rank < bound } else { rank > bound })
                    {
                        conflicts.insert([slot, above]);
                        conflicts.insert([above, slot]);
                    }
                }
            }
        }
        finish(&work)?;
        Ok(conflicts)
    }

    fn vertical(
        &mut self,
        graph: &PlacementGraph,
        conflicts: &HashSet<[RankSlot; 2]>,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let mut work = guard(cancellation, "VerticalAlignment")?;
        let mut last_rank = None;
        for &slot in &self.order {
            step(&mut work)?;
            if self.nodes[slot].previous.is_none() {
                last_rank = None;
            }
            for i in 0..self.nodes[slot].medians.len() {
                step(&mut work)?;
                let median = self.nodes[slot].medians[i];
                let rank = graph.items[self.nodes[median].node].rank;
                if conflicts.contains(&[self.nodes[slot].node, self.nodes[median].node])
                    || self.nodes[slot].aligned != slot
                    || last_rank.is_some_and(|prior| {
                        if self.orientation.left_to_right {
                            prior >= rank
                        } else {
                            prior <= rank
                        }
                    })
                {
                    continue;
                }
                let root = self.nodes[median].root;
                self.nodes[median].aligned = slot;
                self.nodes[slot].root = root;
                self.nodes[slot].aligned = root;
                self.nodes[root].width = self.nodes[root].width.max(self.nodes[slot].width);
                for side in 0..2 {
                    self.nodes[root].padding[side] =
                        self.nodes[root].padding[side].max(self.nodes[slot].padding[side]);
                }
                last_rank = Some(rank);
            }
        }
        finish(&work)
    }
}

fn median(values: &[f64]) -> f64 {
    use std::cmp::Ordering;

    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| {
        a.partial_cmp(b)
            .unwrap_or_else(|| match (a.is_nan(), b.is_nan()) {
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                _ => Ordering::Equal,
            })
    });
    let middle = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        sorted[middle - 1] / 2.0 + sorted[middle] / 2.0
    } else {
        sorted[middle]
    }
}

fn guard<'a>(cancellation: Cancellation<'a>, stage: &'static str) -> Result<WorkGuard<'a>, Error> {
    WorkGuard::new(cancellation, stage, MAX_ENGINE_WORK_UNITS).map_err(WorkError::into_layout_error)
}

fn step(work: &mut WorkGuard<'_>) -> Result<(), Error> {
    work.step().map_err(WorkError::into_layout_error)
}

fn finish(work: &WorkGuard<'_>) -> Result<(), Error> {
    work.finish().map_err(WorkError::into_layout_error)
}
