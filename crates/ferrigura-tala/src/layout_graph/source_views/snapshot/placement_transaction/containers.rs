// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{transaction,transaction_marks,node}.go.

use std::collections::{HashMap, HashSet};

use super::commit::{Batch, ContextPoll, ancestors, may_interact};
use super::{
    Box, ContainerMemo, GraphArena, PlacementTransaction, ViewId, WorkGuard, charge, finish, step,
};
use crate::{Error, Point};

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
        let mut keys: Vec<_> = arena.containers(self.view).keys().copied().collect();
        keys.sort_unstable_by_key(|node| node.map(|node| arena.ordered_graph.nodes[node].id));
        let mut fixed = FixedOrigins::default();
        for key in keys {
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
        let key = |slot: usize| {
            let record = &arena.ordered_graph.nodes[slot];
            (record.width * record.height, record.id)
        };
        positioned.sort_unstable_by(|&a, &b| {
            let (area_a, id_a) = key(a);
            let (area_b, id_b) = key(b);
            area_a
                .partial_cmp(&area_b)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| id_a.cmp(&id_b))
        });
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

    pub(super) fn extend_existing_near(&self, node: usize, exceptions: &mut HashSet<usize>) {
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
    ) -> Result<(HashSet<usize>, usize), Error> {
        let state = &arena.node_state[node];
        let mut exceptions = HashSet::new();
        let mut listed = 0;
        if state.is_container
            || state.is_cluster_vessel
            || arena.sequences(self.view).contains_key(&node)
        {
            let (descendants, units) = arena.descendants(self.view, Some(node), true);
            charge(work, units)?;
            finish(work)?;
            listed += descendants.len();
            exceptions.extend(descendants);
        }
        if arena.ordered_graph.nodes[node].parent.is_some() || state.sequence.is_some() {
            let parents = ancestors(arena, node, work)?;
            listed += parents.len();
            exceptions.extend(parents);
        }
        Ok((exceptions, listed))
    }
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
        let position = self.node_state[node]
            .top_left
            .as_mut()
            .expect("position is present");
        position.x += min.x - inside.x;
        position.y += min.y - inside.y;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct FixedOrigins {
    scopes: HashMap<ViewId, HashMap<Option<usize>, Point>>,
}

impl FixedOrigins {
    pub(super) fn get(&mut self, arena: &GraphArena, node: usize) -> Option<Point> {
        let owner = arena.node_state[node].graph?;
        let scope = self.scopes.entry(owner).or_insert_with(|| {
            let mut values = HashMap::new();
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
