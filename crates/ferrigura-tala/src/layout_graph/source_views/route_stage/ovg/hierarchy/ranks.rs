// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_hierarchy,ovg_resource}.go.

use std::cmp::Ordering;

use super::{GraphArena, OVG_PADDING, SourceOvg, SourceOvgBuild, SourceRouteGuard};
use crate::fast_hash::FastHashMap;
use crate::layout_graph::geometry::{Bounds, go_max, go_min};
use crate::ovg_seed::point_key;
use crate::{Error, Point};

const TOP: u8 = 1;
const LEFT: u8 = 2;
const BOTTOM: u8 = 4;
const RIGHT: u8 = 8;

pub(crate) struct HierarchyAxes {
    pub(crate) xs: FastHashMap<u64, f64>,
    pub(crate) ys: FastHashMap<u64, f64>,
}

impl SourceOvg {
    pub(crate) fn add_source_hierarchy_ranks(
        &mut self,
        arena: &GraphArena,
        membership: &FastHashMap<usize, usize>,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<HierarchyAxes, Error> {
        work.check()?;
        let mut nodes_by_level = FastHashMap::<usize, Vec<usize>>::default();
        for (&node, &level) in membership {
            work.step(stage)?;
            nodes_by_level.entry(level).or_default().push(node);
        }
        let mut levels = Vec::with_capacity(nodes_by_level.len());
        for &level in nodes_by_level.keys() {
            work.step(stage)?;
            levels.push(level);
        }
        work.reserve_sort(stage, levels.len())?;
        levels.sort_unstable();
        let mut rows = Vec::with_capacity(levels.len());
        for level in levels {
            let mut row = nodes_by_level
                .remove(&level)
                .expect("known populated level");
            work.reserve_sort(stage, row.len())?;
            row.sort_by(|&a, &b| {
                let a_x = left(arena, a).x;
                let b_x = left(arena, b).x;
                compare_coordinate(a_x, b_x).then_with(|| {
                    arena.ordered_graph.nodes[a]
                        .id
                        .cmp(&arena.ordered_graph.nodes[b].id)
                })
            });
            rows.push(row);
        }

        let [[min_x, max_x], _] = self.source_hierarchy_bounds(work, stage)?;
        let left_x = ((min_x - OVG_PADDING) / OVG_PADDING).floor() * OVG_PADDING;
        let width = ((max_x - left_x) / OVG_PADDING).ceil() * OVG_PADDING;
        let right_x = left_x + width + OVG_PADDING;
        let mut ys = FastHashMap::default();
        for adjacent in rows.windows(2) {
            work.step(stage)?;
            let [above, below] = [&adjacent[0][..], &adjacent[1][..]];
            let level_ys = self.add_boundary_nodes_above_level(
                arena,
                [above, below],
                membership,
                [left_x, right_x],
                work,
                stage,
            )?;
            self.add_rank_port_aligned_nodes([above, below], &level_ys, work, stage)?;
            for y in level_ys {
                ys.insert(point_key(Point { x: 0.0, y }).1, y);
            }
        }
        let xs = self.add_level_nodes(arena, &rows, [left_x, right_x], work, stage)?;
        Ok(HierarchyAxes { xs, ys })
    }

    pub(crate) fn source_hierarchy_bounds(
        &self,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Bounds, Error> {
        let Some(&first) = self.active.first() else {
            work.check()?;
            return Ok([[f64::NEG_INFINITY, f64::INFINITY]; 2]);
        };
        let mut xs = [self.vertices[first].point.x; 2];
        let mut ys = [self.vertices[first].point.y; 2];
        for &slot in &self.active {
            let vertex = &self.vertices[slot];
            work.step(stage)?;
            xs = [go_min(xs[0], vertex.point.x), go_max(xs[1], vertex.point.x)];
            ys = [go_min(ys[0], vertex.point.y), go_max(ys[1], vertex.point.y)];
        }
        work.check()?;
        Ok([xs, ys])
    }

    fn add_boundary_nodes_above_level(
        &mut self,
        arena: &GraphArena,
        [above, below]: [&[usize]; 2],
        levels: &FastHashMap<usize, usize>,
        [left_x, right_x]: [f64; 2],
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Vec<f64>, Error> {
        work.check()?;
        let mut min_below = f64::INFINITY;
        let mut edges_above = 1.0;
        for &node in below {
            work.step(stage)?;
            min_below = go_min(min_below, left(arena, node).y);
            for &edge in &arena.ordered_graph.nodes[node].incident_edges {
                work.step(stage)?;
                let edge = &arena.ordered_graph.edges[edge];
                let adjacent = if edge.from == node {
                    edge.to
                } else {
                    edge.from
                };
                if edge.from != edge.to
                    && levels
                        .get(&adjacent)
                        .is_some_and(|&level| level < levels[&node])
                {
                    edges_above += 1.0;
                }
            }
        }
        let mut max_above = f64::NEG_INFINITY;
        for &node in above {
            work.step(stage)?;
            max_above = go_max(
                max_above,
                left(arena, node).y + arena.ordered_graph.nodes[node].height,
            );
        }
        let level_distance = min_below - max_above;
        let lines = go_min(edges_above, level_distance / OVG_PADDING);
        let spacing = go_max((level_distance / lines).ceil(), OVG_PADDING);
        let mut ys = Vec::new();
        let mut y = min_below;
        for _ in 0..(lines as i64).saturating_sub(1) {
            work.step(stage)?;
            y -= spacing;
            ys.push(y);
            self.add_point(Point { x: left_x, y }, work, stage)?;
            self.add_point(Point { x: right_x, y }, work, stage)?;
        }
        work.check()?;
        Ok(ys)
    }

    fn add_rank_port_aligned_nodes(
        &mut self,
        [above, below]: [&[usize]; 2],
        ys: &[f64],
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        for &y in ys {
            work.step(stage)?;
            for (row, side) in [(above, BOTTOM), (below, TOP)] {
                for &node in row {
                    work.step(stage)?;
                    for port in self.ports_by_side(node, side, work, stage)? {
                        let x = self.vertices[port].point.x;
                        self.add_point(Point { x, y }, work, stage)?;
                    }
                }
            }
        }
        work.check()
    }

    fn add_level_nodes(
        &mut self,
        arena: &GraphArena,
        rows: &[Vec<usize>],
        [min_x, max_x]: [f64; 2],
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<FastHashMap<u64, f64>, Error> {
        work.check()?;
        let mut xs = FastHashMap::default();
        for row in rows {
            work.step(stage)?;
            let mut last = false;
            let mut index = 0;
            let mut node = row[index];
            let mut ports = self.ports_by_side(node, LEFT, work, stage)?;
            let mut x = min_x;
            while x <= max_x {
                work.step(stage)?;
                xs.insert(point_key(Point { x, y: 0.0 }).0, x);
                for &port in &ports {
                    let y = self.vertices[port].point.y;
                    self.add_point(Point { x, y }, work, stage)?;
                }
                if !last && x >= left(arena, node).x - OVG_PADDING {
                    let next = left(arena, node).x + arena.ordered_graph.nodes[node].width;
                    x = (next / OVG_PADDING).ceil() * OVG_PADDING;
                    ports = self.ports_by_side(node, RIGHT, work, stage)?;
                    last = index == row.len() - 1;
                    if !last {
                        index += 1;
                        node = row[index];
                        ports.extend(self.ports_by_side(node, LEFT, work, stage)?);
                    }
                }
                x += OVG_PADDING;
            }
        }
        work.check()?;
        Ok(xs)
    }
}

fn left(arena: &GraphArena, node: usize) -> Point {
    arena.node_state[node]
        .top_left
        .expect("checked hierarchy position")
}

fn compare_coordinate(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b)
        .unwrap_or_else(|| b.is_nan().cmp(&a.is_nan()))
}
