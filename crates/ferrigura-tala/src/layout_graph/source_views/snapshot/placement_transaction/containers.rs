// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{transaction,transaction_marks,node}.go.

use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::layout_graph::{scratch::ScratchLease, source_views::ancestry::DescendantScratch};
use std::cmp::Ordering;

use super::commit::{Batch, ContextPoll, ancestors, may_interact};
use super::{
    Box, ContainerMemo, GraphArena, PlacementTransaction, ViewId, WorkGuard, charge, finish, step,
};
use crate::{Error, Point};

#[cfg(test)]
mod overlap_tests;
#[cfg(test)]
pub(super) use overlap_tests::random_container_graph;

impl PlacementTransaction {
    pub(super) fn apply_container_checks(
        &self,
        arena: &mut GraphArena,
        poll: &mut ContextPoll<'_>,
        work: &mut WorkGuard<'_>,
        mut memo: Option<&mut ContainerMemo>,
    ) -> Result<bool, Error> {
        self.wrap_containers(arena, poll, work, memo.as_deref_mut())?;
        if let Some(memo) = memo
            && poll.is_signal()
            && !self.geometry.has_fixed_top_left
            && memo.check(self, arena, poll, work)?
        {
            return Ok(false);
        }
        let mut fixed = FixedOrigins::default();
        for key in container_check_order(arena, self.view) {
            step(work)?;
            poll.err()?;
            let Some(container) = key else {
                continue;
            };
            let Some(area) = arena.node_box(container)? else {
                continue;
            };
            let origin = fixed.get(arena, container);
            let mut batch = Batch::new(work);
            let bad = self.bad_structure(arena, container, area, origin, &mut batch);
            if batch.flush_result(bad)? {
                return Ok(true);
            }
            if arena.node_state[container].cluster.is_some() {
                finish(work)?;
            } else if self.container_overlap_bad(arena, container, area, work)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn wrap_containers(
        &self,
        arena: &mut GraphArena,
        poll: &mut ContextPoll<'_>,
        work: &mut WorkGuard<'_>,
        mut memo: Option<&mut ContainerMemo>,
    ) -> Result<(), Error> {
        let containers = arena.containers(self.view);
        let mut positioned: Vec<_> = containers
            .keys()
            .flatten()
            .filter_map(|&node| arena.node_state[node].top_left.map(|_| node))
            .collect();
        charge(work, containers.len() as i64)?;
        sort_containers_for_wrapping(arena, &mut positioned);
        for container in positioned {
            poll.err()?;
            if let Some(memo) = memo.as_deref_mut() {
                memo.wrap(arena, container)?;
            } else {
                arena.wrap_container_children(container)?;
            }
            step(work)?;
        }
        finish(work)
    }

    fn container_overlap_bad(
        &self,
        arena: &GraphArena,
        node: usize,
        area: Box,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let (mut exceptions, listed) = self.container_exceptions(arena, node, work)?;
        self.extend_existing_near(node, &mut exceptions);
        let mut batch = Batch::new(work);
        batch.units += listed as i64;
        let nodes = &arena.view(self.view).nodes;
        for (i, &other) in nodes.iter().enumerate() {
            let Some(bounds) = arena.node_box(other)? else {
                continue;
            };
            if other == node || !may_interact(area, bounds) || exceptions.contains(&other) {
                continue;
            }
            let mut units = 0;
            let gap = arena.node_gap_counted(
                node,
                other,
                Point {
                    x: area.x,
                    y: area.y,
                },
                &mut units,
            );
            batch.units += units;
            let gap = match gap {
                Ok(gap) => gap as f64,
                Err(error) => {
                    batch.units += (i + 1) as i64;
                    return batch.flush_result(Err(error));
                }
            };
            if area.x < bounds.right() + gap
                && area.right() + gap > bounds.x
                && area.y < bounds.bottom() + gap
                && area.bottom() + gap > bounds.y
            {
                batch.units += (i + 1) as i64;
                return batch.flush_result(Ok(true));
            }
        }
        batch.units += nodes.len() as i64;
        batch.flush()?;
        finish(batch.work)?;
        Ok(false)
    }

    pub(super) fn extend_existing_near(&self, node: usize, exceptions: &mut FastHashSet<usize>) {
        if let Some(&row) = self.existing.index.get(&node) {
            exceptions.extend(
                self.existing.near[row]
                    .iter()
                    .map(|&slot| self.existing.nodes[slot]),
            );
        }
    }

    pub(super) fn container_exceptions(
        &self,
        arena: &GraphArena,
        node: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<(FastHashSet<usize>, usize), Error> {
        let state = &arena.node_state[node];
        let mut scratch = ScratchLease::<DescendantScratch>::new();
        if state.is_container
            || state.is_cluster_vessel
            || arena.sequences(self.view).contains_key(&node)
        {
            let units = arena.walk_descendants(self.view, Some(node), true, &mut scratch);
            charge(work, units)?;
            finish(work)?;
            scratch.except_descendants();
        }
        if arena.ordered_graph.nodes[node].parent.is_some() || state.sequence.is_some() {
            let parents = ancestors(arena, node, work)?;
            scratch.exceptions.extend(parents);
        }
        let listed = scratch.exceptions.len();
        Ok((scratch.exceptions.iter().copied().collect(), listed))
    }
}

fn sort_containers_for_wrapping(arena: &GraphArena, slots: &mut [usize]) {
    crate::go_sort::sort(slots, |first, second| {
        let a = &arena.ordered_graph.nodes[first];
        let b = &arena.ordered_graph.nodes[second];
        let a_area = a.width * a.height;
        let b_area = b.width * b.height;
        if a_area == b_area {
            a.id < b.id
        } else {
            a_area < b_area
        }
    });
}

fn container_check_order(arena: &GraphArena, view: ViewId) -> Vec<Option<usize>> {
    let mut keys = arena.containers(view).keys().copied().collect::<Vec<_>>();
    keys.sort_unstable_by(|a, b| match (a, b) {
        (Some(a), Some(b)) => compare_container_keys(arena, *a, *b),
        _ => a.cmp(b),
    });
    keys
}

fn compare_container_keys(arena: &GraphArena, a: usize, b: usize) -> Ordering {
    let first = &arena.ordered_graph.nodes[a];
    let second = &arena.ordered_graph.nodes[b];
    let a = arena.node_state[a].top_left;
    let b = arena.node_state[b].top_left;
    first
        .id
        .cmp(&second.id)
        .then_with(|| a.is_some().cmp(&b.is_some()))
        .then_with(|| {
            a.zip(b).map_or(Ordering::Equal, |(a, b)| {
                compare_f64(a.x, b.x).then_with(|| compare_f64(a.y, b.y))
            })
        })
        .then_with(|| compare_f64(first.width, second.width))
        .then_with(|| compare_f64(first.height, second.height))
}

fn compare_f64(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b)
        .unwrap_or_else(|| b.is_nan().cmp(&a.is_nan()))
}

impl GraphArena {
    pub(super) fn wrap_container_children(&mut self, node: usize) -> Result<(), Error> {
        if !self.node_state[node].is_container {
            return Ok(());
        }
        let owner = self.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        let children = self
            .containers(owner)
            .get(&Some(node))
            .map_or(&[][..], Vec::as_slice);
        let [min, max] = self.frame_fit_bounds(node, children)?;
        let padding = self.container_padding(owner, Some(node), false);
        let required = [max.x - min.x, max.y - min.y];
        let [width, height] = self.fitted_dimensions(node, required, padding);
        let record = &mut self.ordered_graph.nodes[node];
        record.width = width;
        record.height = height;
        let origin = self.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
        let inside = self.source_shape_kind(node).inside_placement(
            origin,
            [width, height],
            required,
            padding,
        );
        self.translate_node_position(
            node,
            Point {
                x: min.x - inside.x,
                y: min.y - inside.y,
            },
        )
    }
}

#[derive(Default)]
pub(super) struct FixedOrigins {
    scopes: FastHashMap<ViewId, FastHashMap<Option<usize>, Point>>,
}

impl FixedOrigins {
    pub(super) fn get(&mut self, arena: &GraphArena, node: usize) -> Option<Point> {
        let owner = arena.node_state[node].graph?;
        let scope = self.scopes.entry(owner).or_insert_with(|| {
            let mut values = FastHashMap::default();
            for &candidate in &arena.view(owner).nodes {
                if let Some((position, fixed)) = arena.node_state[candidate]
                    .top_left
                    .zip(arena.ordered_graph.nodes[candidate].fixed_top_left)
                {
                    values
                        .entry(arena.owning_container(candidate))
                        .or_insert(Point {
                            x: position.x - fixed.x,
                            y: position.y - fixed.y,
                        });
                }
            }
            values
        });
        scope.get(&arena.owning_container(node)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_graph::source_views::tests::arena;

    #[test]
    fn source_container_wrapping_order_matches_pinned_sort_slice() {
        let mut rng = crate::go_rand::GoRand::new(3);
        let mut digest = 0xcbf2_9ce4_8422_2325_u64;
        for trial in 0..3000 {
            let count = rng.int31n(60);
            let mut graph = arena(count, &[]);
            for node in &mut graph.ordered_graph.nodes {
                let width = f64::from(u32::try_from(1 + rng.int31n(6)).unwrap());
                node.width = if rng.int31n(15) == 0 { f64::NAN } else { width };
                node.id = i64::try_from(rng.int31n(count + 1)).unwrap();
                node.height = f64::from(u32::try_from(1 + rng.int31n(3)).unwrap());
            }
            let mut slots: Vec<_> = (0..count).collect();
            sort_containers_for_wrapping(&graph, &mut slots);
            for &slot in &slots {
                digest = (digest ^ u64::try_from(slot + 1).unwrap()).wrapping_mul(0x100_0000_01b3);
            }
            digest = digest.wrapping_mul(0x100_0000_01b3);
            println!(
                "TALA_LAYOUTGRAPH_SORT_IMAGE {}",
                serde_json::json!([format!("container order {trial}"), slots])
            );
        }
        // Regenerate with the pinned upstream comparator in check-source-sort-image.mjs.
        assert_eq!(digest, 0x320e_9439_2c53_45ef);
    }

    #[test]
    fn stepped_container_checks_sort_keys_by_id_then_source_geometry() {
        let mut arena = arena(10, &[]);
        let view = arena.root();
        let containers = [0, 2, 4, 6, 8];
        arena.containers_mut(view).insert(None, containers.to_vec());
        for (&slot, id) in containers.iter().zip([9, 3, 7, 3, 1]) {
            let n = &mut arena.ordered_graph.nodes[slot];
            n.id = id;
            arena.node_state[slot].is_container = true;
            arena.node_state[slot].top_left = Some(Point {
                x: slot as f64 * 50.0,
                y: 0.0,
            });
            arena.ordered_graph.nodes[slot + 1].id = 100 + id;
            arena.ordered_graph.nodes[slot + 1].parent = Some(slot);
            arena
                .containers_mut(view)
                .insert(Some(slot), vec![slot + 1]);
        }
        assert_eq!(
            container_check_order(&arena, view),
            [None, Some(8), Some(2), Some(6), Some(4), Some(0)]
        );
        let position = arena.node_state[2].top_left;
        arena.node_state[2].top_left = arena.node_state[6].top_left;
        arena.node_state[6].top_left = position;
        assert_eq!(
            container_check_order(&arena, view),
            [None, Some(8), Some(6), Some(2), Some(4), Some(0)]
        );
        arena.node_state[2].top_left = None;
        assert_eq!(
            container_check_order(&arena, view),
            [None, Some(8), Some(2), Some(6), Some(4), Some(0)]
        );
    }
}
