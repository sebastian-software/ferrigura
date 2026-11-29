// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{placement,loop_clearance}.go.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{Body, GraphArena, PlacementGraph, ViewId, rows};
use crate::go_rand::GoRand;
use crate::layout_graph::Direction;
use crate::layout_graph::bounds::node_bounding_box_values;
use crate::layout_graph::geometry::{go_max, go_min};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::{Error, Point};

#[derive(Clone, Copy, Default)]
pub(crate) struct PlacementOptions {
    pub(crate) compact_spacing: bool,
    pub(crate) clear_loop_ranks: bool,
}

pub(crate) fn place_nodes_in_hierarchy(
    arena: &mut GraphArena,
    view: ViewId,
    random: &mut GoRand,
    cancellation: Cancellation<'_>,
    transaction_work: &mut WorkGuard<'_>,
    options: PlacementOptions,
) -> Result<(), Error> {
    place_hierarchy_with_random(
        arena,
        view,
        Some(random),
        cancellation,
        transaction_work,
        options,
    )
}

pub(in crate::layout_graph::source_hierarchy) fn place_hierarchy_with_random(
    arena: &mut GraphArena,
    view: ViewId,
    random: Option<&mut GoRand>,
    cancellation: Cancellation<'_>,
    transaction_work: &mut WorkGuard<'_>,
    options: PlacementOptions,
) -> Result<(), Error> {
    let &first = arena.view(view).nodes.first().ok_or(Error::InvalidGraph)?;
    if let Some(id) = arena.node_state[first].hierarchy {
        for &node in arena.hierarchy_records[id.0].levels.keys() {
            if cancellation.reason().is_some() {
                return Err(Error::Cancelled);
            }
            if arena.ordered_graph.nodes[node].fixed_top_left.is_some() {
                return Ok(());
            }
        }
    }
    transaction_work
        .finish()
        .map_err(WorkError::into_layout_error)?;
    arena.geometry_transaction(view, transaction_work, |arena, work| {
        let mut graph = PlacementGraph::from_component(arena, view, random)?;
        graph.minimize_crossings()?;
        graph.sift(arena)?;
        graph.place_and_align_levels(arena, view, options, cancellation)?;

        let direction = rows::direction(arena, view);
        if let Some(direction @ (Direction::Left | Direction::Top)) = direction {
            mirror_rank_blocks(arena, view, direction)?;
        }
        if options.clear_loop_ranks {
            graph.clear_loop_ranks(arena, view, direction, work)?;
        }
        Ok(())
    })
}

impl PlacementGraph {
    fn place_and_align_levels(
        &mut self,
        arena: &mut GraphArena,
        view: ViewId,
        options: PlacementOptions,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let horizontal = rows::is_horizontal(arena, view);
        if horizontal {
            rows::transpose(arena, view);
        }
        let aligned = catch_unwind(AssertUnwindSafe(|| {
            self.place_rank_rows(arena, view, horizontal, options.compact_spacing)?;
            #[cfg(test)]
            super::super::atomicity_tests::checkpoint(arena);

            self.remove_table_columns()?;
            self.initialize_ranks();
            self.align_hierarchy(arena, view, options.compact_spacing, cancellation)
        }));
        if horizontal {
            rows::transpose(arena, view);
        }
        match aligned {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn clear_loop_ranks(
        &self,
        arena: &mut GraphArena,
        view: ViewId,
        direction: Option<Direction>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let horizontal = rows::is_horizontal(arena, view);
        let reverse = direction
            == Some(if horizontal {
                Direction::Left
            } else {
                Direction::Top
            });
        let mut previous_end = f64::NEG_INFINITY;
        let mut previous_had_loops = false;
        let mut shift = 0.0;
        for level in 0..self.levels.len() {
            let row = self.levels.get(&level).ok_or(Error::InvalidGraph)?;
            let mut start = f64::INFINITY;
            let mut end = f64::NEG_INFINITY;
            let mut has_loops = false;
            for &slot in row {
                work.step().map_err(WorkError::into_layout_error)?;
                let Body::Node(node) = self.items[slot].body else {
                    continue;
                };
                let body = arena.bounds_node(node).ok_or(Error::InvalidGraph)?;
                let (min, max) =
                    node_bounding_box_values(body).map_err(|error| error.into_layout_error())?;
                let (lo, hi) = if horizontal {
                    (min.x, max.x)
                } else {
                    (min.y, max.y)
                };
                let (lo, hi) = if reverse { (-hi, -lo) } else { (lo, hi) };
                start = go_min(start, lo);
                end = go_max(end, hi);
                has_loops |= arena.node_state[node].loop_offsets.is_some();
            }
            if start == f64::INFINITY {
                continue;
            }
            if has_loops || previous_had_loops {
                shift = go_max(shift, previous_end + rows::MIN_PORT_CLEARANCE - start);
            }
            previous_end = end + shift;
            previous_had_loops = has_loops;
            if shift == 0.0 {
                continue;
            }
            let delta = if reverse { -shift } else { shift };
            let (dx, dy) = if horizontal {
                (delta, 0.0)
            } else {
                (0.0, delta)
            };
            for &slot in row {
                work.step().map_err(WorkError::into_layout_error)?;
                let Body::Node(node) = self.items[slot].body else {
                    continue;
                };
                translate(arena, node, dx, dy)?;
                if arena.node_state[node].is_container {
                    let descendants = arena
                        .all_descendants_with_work(view, Some(node), true, work)
                        .map_err(WorkError::into_layout_error)?;
                    for child in descendants {
                        work.step().map_err(WorkError::into_layout_error)?;
                        translate(arena, child, dx, dy)?;
                    }
                }
            }
        }
        work.finish().map_err(WorkError::into_layout_error)
    }
}

fn mirror_rank_blocks(
    arena: &mut GraphArena,
    view: ViewId,
    direction: Direction,
) -> Result<(), Error> {
    for index in 0..arena.view(view).nodes.len() {
        let block = arena.view(view).nodes[index];
        let state = &mut arena.node_state[block];
        let before = state.top_left.ok_or(Error::InvalidGraph)?;
        let [left, top, right, bottom] = state.loop_offsets.unwrap_or_default();
        let body = &arena.ordered_graph.nodes[block];
        let after = if direction == Direction::Left {
            Point {
                x: -before.x - body.width + left - right,
                y: before.y,
            }
        } else {
            Point {
                x: before.x,
                y: -before.y - body.height + top - bottom,
            }
        };
        state.top_left = Some(after);
        let (dx, dy) = (after.x - before.x, after.y - before.y);
        if dx == 0.0 && dy == 0.0 {
            continue;
        }
        let children = arena
            .containers(view)
            .get(&Some(block))
            .cloned()
            .unwrap_or_default();
        for child in children {
            translate(arena, child, dx, dy)?;
            for descendant in arena.all_descendants(view, Some(child), true) {
                translate(arena, descendant, dx, dy)?;
            }
        }
    }
    Ok(())
}

fn translate(arena: &mut GraphArena, node: usize, dx: f64, dy: f64) -> Result<(), Error> {
    let point = arena.node_state[node]
        .top_left
        .as_mut()
        .ok_or(Error::InvalidGraph)?;
    point.x += dx;
    point.y += dy;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_graph::source_hierarchy::tests::authored_hierarchy_fixture;

    #[test]
    fn loop_rank_clearance_moves_following_blocks_together() {
        let mut arena = authored_hierarchy_fixture(
            &[
                (1, 60.0, 60.0),
                (2, 60.0, 60.0),
                (3, 10.0, 10.0),
                (4, 60.0, 60.0),
            ],
            &[],
            &[(1, 0), (2, 1), (3, 1), (4, 2)],
        );
        let view = arena.root();
        arena.node_state[1].is_container = true;
        arena.ordered_graph.nodes[2].parent = Some(1);
        arena.containers_mut(view).insert(Some(1), vec![2]);
        for (node, (x, y)) in [(0.0, 0.0), (0.0, 70.0), (15.0, 85.0), (0.0, 190.0)]
            .into_iter()
            .enumerate()
        {
            arena.node_state[node].top_left = Some(Point { x, y });
        }
        arena.node_state[1].loop_offsets = Some([0.0, 55.0, 0.0, 0.0]);
        let mut graph = PlacementGraph::default();
        for (level, node) in [0, 1, 3].into_iter().enumerate() {
            let slot = graph.insert(Body::Node(node), level);
            graph.levels.insert(level, vec![slot]);
        }

        let mut work = WorkGuard::new(Cancellation::None, "test loop clearance", 1000).unwrap();
        graph
            .clear_loop_ranks(&mut arena, view, Some(Direction::Bottom), &mut work)
            .unwrap();
        let y = |node: usize| arena.node_state[node].top_left.unwrap().y;
        assert_eq!(y(1) - 55.0, 60.0 + rows::MIN_PORT_CLEARANCE);
        assert_eq!(y(2) - y(1), 15.0);
        assert_eq!(y(3) - y(1), 120.0);
        let mut work = WorkGuard::new(Cancellation::None, "test loop clearance", 1).unwrap();
        assert_eq!(
            graph.clear_loop_ranks(&mut arena, view, Some(Direction::Bottom), &mut work),
            Err(Error::WorkLimit)
        );
    }
}
