// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/brandes_kopf.go.

use super::{Alignment, AlignmentNode, AlignmentSlot, Body, Orientation, PlacementGraph, RankSlot};
use super::{Cancellation, Error, GraphArena, ViewId, WorkGuard, finish, guard, step};
use crate::layout_graph::source_hierarchy::placement::rows::frames;

const CONTAINER_PADDING: f64 = 60.0;

impl Alignment {
    pub(super) fn create(
        graph: &mut PlacementGraph,
        arena: &GraphArena,
        view: ViewId,
        orientation: Orientation,
        pad_outside: bool,
        cancellation: Cancellation<'_>,
    ) -> Result<Self, Error> {
        let mut work = guard(cancellation, "CreateAlignmentNodes")?;
        let mut alignment = Self {
            nodes: Vec::new(),
            order: Vec::new(),
            orientation,
        };
        let mut by_placement = vec![None; graph.items.len()];
        for level in 0..graph.levels.len() {
            step(&mut work)?;
            let roots = graph.levels.get(&level).ok_or(Error::InvalidGraph)?.clone();
            for slot in alignment.leaves(graph, arena, view, &roots, pad_outside, &mut work)? {
                step(&mut work)?;
                alignment.order.push(slot);
                by_placement[alignment.nodes[slot].node] = Some(slot);
            }
        }
        alignment.order.sort_unstable_by(|&left, &right| {
            let a = &graph.items[alignment.nodes[left].node];
            let b = &graph.items[alignment.nodes[right].node];
            let levels = if orientation.top_down {
                a.level.cmp(&b.level)
            } else {
                b.level.cmp(&a.level)
            };
            levels.then_with(|| {
                if orientation.left_to_right {
                    a.rank.cmp(&b.rank)
                } else {
                    b.rank.cmp(&a.rank)
                }
            })
        });
        finish(&work)?;

        let mut previous = None;
        for &slot in &alignment.order {
            step(&mut work)?;
            let vertex = alignment.nodes[slot].node;
            let node = &graph.items[vertex];
            let prior = previous.filter(|&previous: &AlignmentSlot| {
                graph.items[alignment.nodes[previous].node].level == node.level
            });
            let median = alignment.medians(graph, vertex, &by_placement, &mut work)?;
            let value = &mut alignment.nodes[slot];
            value.previous = prior;
            value.medians = median;
            value.x = if orientation.left_to_right {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
            value.shift = -value.x;
            previous = Some(slot);
        }
        finish(&work)?;
        Ok(alignment)
    }

    fn insert_leaf(&mut self, slot: RankSlot, width: f64) -> AlignmentSlot {
        let align = self.nodes.len();
        self.nodes.push(AlignmentNode {
            node: slot,
            previous: None,
            root: align,
            aligned: align,
            sink: align,
            medians: Vec::new(),
            x: 0.0,
            shift: 0.0,
            width,
            padding: [0.0; 2],
        });
        align
    }

    fn leaves(
        &mut self,
        graph: &mut PlacementGraph,
        arena: &GraphArena,
        view: ViewId,
        roots: &[RankSlot],
        pad: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<AlignmentSlot>, Error> {
        let mut leaves = Vec::new();
        for &slot in roots {
            step(work)?;
            if !graph.items[slot].is_container {
                leaves.push(self.insert_leaf(slot, graph.body_size(arena, slot)[0]));
                continue;
            }

            let children = graph.items[slot].children.clone();
            let descendants = self.leaves(graph, arena, view, &children, true, work)?;
            for upward in [true, false] {
                let connected: Vec<_> = if upward {
                    &graph.items[slot].above
                } else {
                    &graph.items[slot].below
                }
                .iter()
                .copied()
                .collect();
                for peer in connected {
                    step(work)?;
                    if upward {
                        graph.items[slot].above.remove(&peer);
                        graph.items[peer].below.remove(&slot);
                    } else {
                        graph.items[slot].below.remove(&peer);
                        graph.items[peer].above.remove(&slot);
                    }
                    let child =
                        self.closest_leaf(graph, graph.items[peer].rank, &descendants, work)?;
                    graph.connect(child, peer);
                }
            }
            leaves.extend(descendants);
        }
        if pad && let (Some(&left), Some(&right)) = (leaves.first(), leaves.last()) {
            let pad = |alignment: &Self, side, leaf: AlignmentSlot| {
                let slot = alignment.nodes[leaf].node;
                if graph.is_dummy(slot) {
                    return CONTAINER_PADDING;
                }
                if let Some(parent) = graph.items[slot].parent
                    && let Body::Node(parent) = graph.items[parent].body
                {
                    return frames::container_padding(arena, view, parent, true)[side];
                }
                CONTAINER_PADDING
            };
            self.nodes[left].padding[0] += pad(self, 0, left);
            self.nodes[right].padding[1] += pad(self, 2, right);
        }
        Ok(leaves)
    }

    fn closest_leaf(
        &self,
        graph: &PlacementGraph,
        rank: usize,
        possible: &[AlignmentSlot],
        work: &mut WorkGuard<'_>,
    ) -> Result<RankSlot, Error> {
        let first = *possible.first().ok_or(Error::InvalidGraph)?;
        let mut best = self.nodes[first].node;
        let mut difference = graph.items[best].rank.abs_diff(rank);
        for &candidate in possible {
            step(work)?;
            let candidate = self.nodes[candidate].node;
            let current = graph.items[candidate].rank.abs_diff(rank);
            if current < difference {
                best = candidate;
                difference = current;
            }
        }
        Ok(best)
    }

    fn medians(
        &self,
        graph: &PlacementGraph,
        vertex: RankSlot,
        by_placement: &[Option<AlignmentSlot>],
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<AlignmentSlot>, Error> {
        let here = &graph.items[vertex];
        let (peers, level) = if self.orientation.top_down {
            (&here.above, here.level.checked_sub(1))
        } else {
            (&here.below, here.level.checked_add(1))
        };
        let mut neighbors = Vec::new();
        for &peer in peers {
            step(work)?;
            if Some(graph.items[peer].level) == level {
                neighbors.push(by_placement[peer].ok_or(Error::InvalidGraph)?);
            }
        }
        let count = neighbors.len();
        if count == 0 {
            return Ok(neighbors);
        }
        neighbors.sort_unstable_by_key(|&neighbor| graph.items[self.nodes[neighbor].node].rank);
        let mid = count / 2;
        if !count.is_multiple_of(2) {
            return Ok(vec![neighbors[mid]]);
        }
        let (left, right) = (neighbors[mid - 1], neighbors[mid]);
        Ok(if self.orientation.left_to_right {
            vec![left, right]
        } else {
            vec![right, left]
        })
    }
}
