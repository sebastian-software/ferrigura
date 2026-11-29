// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg,ovg_fastpath,ovg_lines,ovg_resource}.go.

use std::collections::HashMap;

use super::{
    OvgResource, SourceOvgBuild, SourceRouteGuard, checked_edge_capacity,
    fast_geometry::SegmentBox,
    intersections::{descends_counted, fixed_overlaps_for, node_bounds},
    ports::SourceOvg,
    source_ovg_distance,
};
use crate::go_sort;
use crate::layout_graph::geometry::Bounds;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::ovg_seed::point_key;
use crate::{Error, Point};

pub(super) const TOP: u8 = 1;
pub(super) const LEFT: u8 = 2;
pub(super) const BOTTOM: u8 = 4;
pub(super) const RIGHT: u8 = 8;

struct Line {
    position: f64,
    nodes: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Rectangle {
    owner: usize,
    bounds: Bounds,
    segment_box: SegmentBox,
}

impl Rectangle {
    fn contains(self, point: Point) -> bool {
        let [[left, right], [top, bottom]] = self.bounds;
        left <= point.x && point.x <= right && top <= point.y && point.y <= bottom
    }
}

impl SourceOvg {
    pub(crate) fn connect_nodes(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let unaccounted = (self.edges.len() as u64).saturating_sub(work.edges);
        if unaccounted != 0 {
            work.reserve(OvgResource::Edges, unaccounted)?;
        }
        let mut eligible = Vec::with_capacity(self.active.len());
        for &slot in &self.active {
            work.step(stage)?;
            if !self.states[slot].tunnel
                && !restricted_sequence_port(arena, &self.vertices[slot].owners, work, stage)?
            {
                eligible.push(slot);
            }
        }
        let [horizontal, vertical] = [true, false].map(|axis| group_lines(self, &eligible, axis));
        let capacity = checked_edge_capacity(
            self.edges.len() as u64,
            eligible.len() as u64,
            horizontal.len() as u64,
            vertical.len() as u64,
            work.limits.edges,
            isize::MAX as u64,
        )
        .map_err(|_| Error::WorkLimit)?;
        self.edges
            .try_reserve_exact(capacity - self.edges.len())
            .map_err(|_| Error::WorkLimit)?;
        let fixed = fixed_overlaps_for(
            &mut self.fixed_overlaps,
            arena,
            view,
            &self.inside,
            work,
            stage,
        )?;
        let rectangles = self
            .inside
            .iter()
            .copied()
            .filter(|node| !fixed.contains(node))
            .map(|owner| {
                let bounds = node_bounds(arena, owner)?;
                Ok(Rectangle {
                    owner,
                    bounds,
                    segment_box: SegmentBox::new(Some(bounds)),
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let mut candidates = Vec::new();
        for (is_horizontal, lines) in [(true, horizontal), (false, vertical)] {
            work.step_many(stage, lines.len() as u64)?;
            work.reserve_sort(stage, lines.len())?;
            let mut sweep = Sweep {
                arena,
                rectangles: &rectangles,
                candidates: &mut candidates,
                is_horizontal,
            };
            for mut line in lines {
                work.step(stage)?;
                self.connect_on_line(&mut line, &mut sweep, work, stage)?;
            }
        }
        Ok(())
    }

    fn connect_on_line(
        &mut self,
        line: &mut Line,
        sweep: &mut Sweep<'_>,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let along = usize::from(!sweep.is_horizontal);
        let cross = 1 - along;
        sweep.candidates.clear();
        for (index, rect) in sweep.rectangles.iter().enumerate() {
            let [start, end] = rect.bounds[cross];
            if start <= line.position && line.position <= end {
                sweep.candidates.push(index);
            }
        }
        work.step_many(stage, self.inside.len() as u64)?;
        work.reserve_sort(stage, sweep.candidates.len())?;
        go_sort::sort(sweep.candidates, |a, b| {
            sweep.rectangles[a].bounds[along][0] < sweep.rectangles[b].bounds[along][0]
        });
        work.reserve_sort(stage, line.nodes.len())?;
        go_sort::sort(&mut line.nodes, |a, b| {
            coordinate(self.vertices[a].point, along) < coordinate(self.vertices[b].point, along)
        });
        let mut start_search = 0;
        for pair in line.nodes.windows(2) {
            let [from, to] = [pair[0], pair[1]];
            let (misdirected, steps) =
                self.misdirected_pair(sweep.arena, from, to, sweep.is_horizontal);
            if misdirected {
                work.step_many(stage, steps + 1)?;
                continue;
            }
            let mut steps = steps + 1;
            let should_connect = self.clear_pair(sweep, [from, to], &mut start_search, &mut steps);
            work.step_many(stage, steps)?;
            if should_connect {
                self.connect_metered(from, to, work, stage)?;
            }
        }
        Ok(())
    }

    fn misdirected_pair(
        &self,
        arena: &GraphArena,
        from: usize,
        to: usize,
        horizontal: bool,
    ) -> (bool, u64) {
        let [first, second] = [&self.vertices[from].owners, &self.vertices[to].owners];
        if first.is_empty() || second.is_empty() {
            return (false, 0);
        }
        let [outward, inward] = if horizontal {
            [RIGHT, LEFT]
        } else {
            [BOTTOM, TOP]
        };
        let mut steps = 0;
        for a in first {
            steps += 1;
            for b in second {
                steps += 1;
                if a.node == b.node {
                    return (false, steps);
                }
                let correct = (a.sides & outward) != 0 && (b.sides & inward) != 0;
                let (below_second, first_steps) = descends_counted(arena, a.node, b.node);
                let (below_first, second_steps) = descends_counted(arena, b.node, a.node);
                steps += first_steps + second_steps;
                if correct || below_second || below_first {
                    return (false, steps);
                }
            }
        }
        (true, steps)
    }

    fn clear_pair(
        &self,
        sweep: &Sweep<'_>,
        [from, to]: [usize; 2],
        start_search: &mut usize,
        steps: &mut u64,
    ) -> bool {
        let [start, end] = [self.vertices[from].point, self.vertices[to].point];
        let along = usize::from(!sweep.is_horizontal);
        for (j, &index) in sweep.candidates.iter().enumerate().skip(*start_search) {
            *steps += 1;
            let rect = sweep.rectangles[index];
            if rect.bounds[along][0] > coordinate(end, along) {
                break;
            }
            let (first, first_steps) = self.segment_through(from, to, rect);
            let (second, second_steps) = self.segment_through(to, from, rect);
            *steps += first_steps + second_steps;
            if first && second {
                let state = &sweep.arena.node_state[rect.owner];
                if !sweep.is_horizontal
                    && state.sequence.is_some()
                    && (rect.bounds[1][0] == end.y || rect.bounds[1][1] == start.y)
                {
                    continue;
                }
                if state.is_container && (rect.contains(start) || rect.contains(end)) {
                    continue;
                }
                return false;
            }
            *start_search = j;
        }
        true
    }

    fn segment_through(&self, from: usize, to: usize, rect: Rectangle) -> (bool, u64) {
        let [first, second] = [&self.vertices[from], &self.vertices[to]];
        let directions = first
            .owners
            .iter()
            .find(|owner| owner.node == rect.owner)
            .map_or(0, |owner| owner.sides);
        let mut steps = 0;
        if directions == 0 {
            return self.segment_through_allowing_ports(
                rect.owner,
                rect.segment_box,
                Some(first.point),
                Some(second.point),
                0,
            );
        }
        // The original orientation enum puts right before bottom and left.
        for direction in [TOP, RIGHT, BOTTOM, LEFT] {
            if directions & direction != 0 {
                let (passes, tested) = self.segment_through_allowing_ports(
                    rect.owner,
                    rect.segment_box,
                    Some(first.point),
                    Some(second.point),
                    direction,
                );
                steps += tested;
                if !passes {
                    return (false, steps);
                }
            }
        }
        (true, steps)
    }

    pub(super) fn segment_through_allowing_ports(
        &self,
        owner: usize,
        bounds: SegmentBox,
        from: Option<Point>,
        to: Option<Point>,
        direction: u8,
    ) -> (bool, u64) {
        let (Some(from), Some(to)) = (from, to) else {
            return (false, 0);
        };
        let allows_port = match direction {
            TOP => from.x == to.x && from.y > to.y,
            BOTTOM => from.x == to.x && from.y < to.y,
            LEFT => from.y == to.y && from.x > to.x,
            RIGHT => from.y == to.y && from.x < to.x,
            _ => false,
        };
        let mut steps = 0;
        if allows_port {
            for &slot in self.ports.get(&owner).into_iter().flatten() {
                steps += 1;
                let point = self.vertices[slot].point;
                if point == from || point == to {
                    return (false, steps);
                }
            }
        }
        (bounds.passes_through(from, to), steps)
    }

    pub(super) fn connect_metered(
        &mut self,
        from: usize,
        to: usize,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.step(stage)?;
        if (self.states[from].center && self.vertices[to].owners.is_empty())
            || (self.states[to].center && self.vertices[from].owners.is_empty())
        {
            return Ok(());
        }
        work.reserve(OvgResource::Edges, 1)?;
        let distance = source_ovg_distance(self.vertices[from].point, self.vertices[to].point);
        self.connect_charged(from, to, distance);
        Ok(())
    }
}

struct Sweep<'a> {
    arena: &'a GraphArena,
    rectangles: &'a [Rectangle],
    candidates: &'a mut Vec<usize>,
    is_horizontal: bool,
}

fn coordinate(point: Point, axis: usize) -> f64 {
    if axis == 0 { point.x } else { point.y }
}

fn group_lines(ovg: &SourceOvg, eligible: &[usize], horizontal: bool) -> Vec<Line> {
    let mut by_coordinate = HashMap::<u64, usize>::new();
    let mut lines = Vec::<Line>::new();
    for &slot in eligible {
        let point = ovg.vertices[slot].point;
        let keys = point_key(point);
        let (position, key) = if horizontal {
            (point.y, keys.1)
        } else {
            (point.x, keys.0)
        };
        if position.is_nan() {
            // A Go float map retains a NaN key for each insertion, but no
            // lookup by that key finds the nodes of its line.
            lines.push(Line {
                position,
                nodes: Vec::new(),
            });
            continue;
        }
        let index = *by_coordinate.entry(key).or_insert_with(|| {
            let index = lines.len();
            lines.push(Line {
                position,
                nodes: Vec::new(),
            });
            index
        });
        lines[index].position = position;
        lines[index].nodes.push(slot);
    }
    lines.sort_by(|a, b| {
        a.position
            .partial_cmp(&b.position)
            .unwrap_or_else(|| b.position.is_nan().cmp(&a.position.is_nan()))
    });
    lines
}

fn restricted_sequence_port(
    arena: &GraphArena,
    owners: &[crate::ovg_seed::PortOwner],
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    for owner in owners {
        work.step(stage)?;
        let Some(id) = arena.node_state[owner.node].sequence else {
            return Ok(false);
        };
        let sequence = &arena.sequence_records[id.0].nodes;
        if owner.sides == 0
            || owner.sides & (TOP | BOTTOM) != 0
            || owner.sides & LEFT != 0 && sequence.first() == Some(&owner.node)
            || owner.sides & RIGHT != 0 && sequence.last() == Some(&owner.node)
        {
            return Ok(false);
        }
    }
    work.check()?;
    Ok(!owners.is_empty())
}
