// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ordinary_fan_lanes.go.

use std::collections::{HashMap, HashSet};

use super::*;
use crate::{
    layout_graph::source_views::{
        cluster_optimization::source_mul_add,
        route_stage::{shortcut::shortcut_segments_meet, stable_source_route_sort},
    },
    ovg_seed::flat_search::SourceFanFace as Face,
};

#[cfg(test)]
mod tests;

const STAGE: &str = "RefineOrdinaryFanLanes";

impl GraphArena {
    pub(in crate::layout_graph::source_views::route_stage::refine_selected) fn refine_source_ordinary_fan(
        &mut self,
        view: ViewId,
        selected: &[usize],
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let graph = self.view(view);
        if selected.len() < 2
            || selected.len() > graph.edges.len()
            || self.shortcut_input_too_large(view)
            || graph.is_root_hierarchy
            || graph.nodes.iter().any(|&slot| {
                let node = &self.node_state[slot];
                node.force_hierarchy || node.hierarchy.is_some()
            })
        {
            return check_cancel(cancellation);
        }
        let groups = self.ordinary_arrival_groups(selected)?;
        if groups.is_empty() {
            return check_cancel(cancellation);
        }
        self.run_optional_selected_route_stage(
            view,
            STAGE,
            cancellation,
            true,
            selected,
            |arena, view, work| {
                let Some(env) = FanObstacles::new(arena, view, work)? else {
                    return Ok(());
                };
                for group in groups {
                    env.split_arrival_track(arena, group, work)?;
                }
                Ok(())
            },
        )
    }
}

impl FanObstacles {
    fn split_arrival_track(
        &self,
        arena: &mut GraphArena,
        mut edges: Vec<usize>,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let Some((key, _)) = arena.selected_arrival(edges[0])? else {
            return Ok(());
        };
        let x_axis = matches!(key.face, Face::Top | Face::Bottom);
        stable_source_route_sort(
            &mut edges,
            |a, b| {
                let first = arena.selected_route(a);
                let second = arena.selected_route(b);
                let (a, b) = (coordinate(first[0], x_axis), coordinate(second[0], x_axis));
                if a == b {
                    coordinate(first[3], x_axis) < coordinate(second[3], x_axis)
                } else {
                    a < b
                }
            },
            work,
        )?;

        let mut source_count = HashMap::new();
        let moving: HashSet<_> = edges.iter().copied().collect();
        for &edge in &edges {
            *source_count
                .entry(arena.ordered_graph.edges[edge].from)
                .or_insert(0_usize) += 1;
        }
        let env = self.with_edges(
            self.edges(arena)
                .iter()
                .copied()
                .filter(|edge| !moving.contains(edge))
                .collect(),
        );
        let first_route = arena.selected_route(edges[0]);
        let sign = 1.0_f64
            .copysign(coordinate(first_route[3], !x_axis) - coordinate(first_route[0], !x_axis));
        let order = if key.increasing { -sign } else { sign };
        let target = arena.node_box(key.target)?.ok_or(Error::InvalidGraph)?;
        let [lo, hi] = side_span(target, x_axis);
        let anchor = coordinate(first_route[3], x_axis);
        let shared_tip = edges[1..]
            .iter()
            .all(|&edge| coordinate(arena.selected_route(edge)[3], x_axis) == anchor);
        let carried = edges.len() - 1;
        let pitch = (3.0 * MARKER_PITCH).min((hi - lo - MARKER_PITCH) / carried as f64);
        if pitch < MARKER_PITCH {
            return Ok(());
        }
        let mut source_rank = HashMap::new();
        let (mut before, mut after) = (0.0, 0.0);
        let mut last_target = f64::NEG_INFINITY;
        let mut proposed: Vec<[Point; 4]> = Vec::new();
        for (index, &edge) in edges.iter().enumerate() {
            let record = &arena.ordered_graph.edges[edge];
            let path = arena.selected_route(edge);
            let rank = source_rank.entry(record.from).or_insert(0_usize);
            let count = source_count[&record.from];
            let mut src = coordinate(path[0], x_axis);
            if count > 1 {
                let body = arena.node_box(record.from)?.ok_or(Error::InvalidGraph)?;
                let [low, high] = side_span(body, x_axis);
                let width = (count - 1) as f64 * MARKER_PITCH;
                let first = (low + MARKER_PITCH / 2.0)
                    .max((src - width / 2.0).min(high - MARKER_PITCH / 2.0 - width));
                src = source_mul_add(*rank as f64, MARKER_PITCH, first);
                if src > high - MARKER_PITCH / 2.0 {
                    return Ok(());
                }
            }
            *rank += 1;
            let track = source_mul_add(
                order * CORNER_RADIUS,
                index as f64 - carried as f64 / 2.0,
                key.track,
            );
            let low = (lo + MARKER_PITCH / 2.0).max(last_target + MARKER_PITCH);
            let high = source_mul_add(
                -((carried - index) as f64),
                MARKER_PITCH,
                hi - MARKER_PITCH / 2.0,
            );
            if high < low {
                return Ok(());
            }
            let mut desired = if key.increasing { low } else { high };
            if shared_tip {
                let steps = if key.increasing {
                    index as isize - carried as isize
                } else {
                    index as isize
                };
                desired = low.max(high.min(source_mul_add(steps as f64, pitch, anchor)));
            }
            let mut candidate = None;
            let start = at_coordinate(path[0], x_axis, src);
            let first = at_coordinate(start, !x_axis, track);
            for offset in [0.0, 4.0, 8.0, 12.0, 16.0, 24.0, 32.0] {
                let dst = if key.increasing {
                    desired + offset
                } else {
                    desired - offset
                };
                if dst < low || dst > high {
                    continue;
                }
                let end = at_coordinate(path[3], x_axis, dst);
                let last = at_coordinate(end, !x_axis, track);
                if (dst > src) != key.increasing
                    || (dst - src).abs() < 2.0 * CORNER_RADIUS
                    || sign * (track - coordinate(start, !x_axis)) < 2.0 * CORNER_RADIUS
                    || sign * (coordinate(end, !x_axis) - track) < 2.0 * CORNER_RADIUS
                {
                    continue;
                }
                let points = [start, first, last, end];
                if env.arrival_lane_clear(arena, edge, &points, work)? {
                    candidate = Some(points);
                    last_target = dst;
                    break;
                }
            }
            let Some(candidate) = candidate else {
                return Ok(());
            };
            for prior in &proposed {
                if prior.windows(2).any(|first| {
                    candidate
                        .windows(2)
                        .any(|second| shortcut_segments_meet(first, second))
                }) {
                    return Ok(());
                }
            }
            before += length(path);
            after += length(&candidate);
            proposed.push(candidate);
        }
        if after <= before + EPSILON {
            for (edge, route) in edges.into_iter().zip(proposed) {
                arena.edge_routes.insert(edge, route.to_vec());
            }
        }
        Ok(())
    }

    fn arrival_lane_clear(
        &self,
        arena: &GraphArena,
        edge: usize,
        points: &[Point],
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let record = &arena.ordered_graph.edges[edge];
        let path = arena.selected_route(edge);
        let mut obstacles = Vec::new();
        for &node in self.nodes(arena) {
            work.step()?;
            if node == record.from || node == record.to {
                continue;
            }
            if arena.node_state[node].is_container
                && (arena.is_descendant_of(record.from, node)
                    || arena.is_descendant_of(record.to, node))
            {
                if !arena.source_shape_kind(node).is_rectangular() {
                    return Ok(false);
                }
                let body = arena.node_box(node)?.ok_or(Error::InvalidGraph)?;
                let region = |point: Point| {
                    [
                        point.x < body.x,
                        point.x > body.right(),
                        point.y < body.y,
                        point.y > body.bottom(),
                    ]
                };
                if points
                    .iter()
                    .zip(path)
                    .any(|(&after, &before)| region(after) != region(before))
                {
                    return Ok(false);
                }
                continue;
            }
            obstacles.push(node);
        }
        self.with_obstacles(obstacles)
            .clear_hierarchy_corridor(arena, edge, points, work)
    }
}
