// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length,obstruction_bounds}.go.

use std::cmp::Ordering;

use crate::layout_graph::scratch::MAX_RETAINED_ENTRIES;

use super::{GraphArena, ViewId, ancestry::ScoringAncestry, source_mul_add};
use crate::Point;
use crate::context::Cancelled;
use crate::geometry::Box;
use crate::layout_graph::geometry::{
    go_max, go_min, interval_gap, segment_intersects_normalized_box,
};
use crate::placement_cost::poll::ScoringPoll;

const SIDE_EDGE_SPACING: f64 = 40.0;

pub(super) struct EdgeRoute {
    straight: Segment,
    diagonals: Option<[BentRoute; 2]>,
    alt_inputs: Option<([Box; 2], [Point; 2], i8)>,
    grouped: bool,
}

type Segment = [Point; 2];
type BentRoute = [Segment; 2];

struct AlternativeRoutes {
    paths: [Option<BentRoute>; 2],
    blocked: [bool; 2],
}

impl EdgeRoute {
    pub(super) fn new([a, b]: [Box; 2], direction: i8, grouped: bool) -> Self {
        let ac = box_center(a);
        let bc = box_center(b);
        let centers = [ac, bc];
        let diagonal = direction % 2 != 0;
        let diagonals = (!grouped && diagonal).then(|| {
            let first_corner = Point { x: ac.x, y: bc.y };
            let second_corner = Point { x: bc.x, y: ac.y };
            [
                [[ac, first_corner], [bc, first_corner]],
                [[ac, second_corner], [bc, second_corner]],
            ]
        });
        let horizontal = direction.abs() == 2;
        let straight = if grouped {
            match direction {
                -1..=1 => [
                    Point {
                        x: ac.x,
                        y: a.bottom(),
                    },
                    Point { x: bc.x, y: b.y },
                ],
                -3 | 3 | 4 => [
                    Point { x: ac.x, y: a.y },
                    Point {
                        x: bc.x,
                        y: b.bottom(),
                    },
                ],
                -2 => [
                    Point {
                        x: a.right(),
                        y: ac.y,
                    },
                    Point { x: b.x, y: bc.y },
                ],
                2 => [
                    Point { x: a.x, y: ac.y },
                    Point {
                        x: b.right(),
                        y: bc.y,
                    },
                ],
                _ => unreachable!("source compass direction"),
            }
        } else if diagonal {
            centers
        } else {
            let mid = if horizontal {
                (go_max(a.y, b.y) + go_min(a.bottom(), b.bottom())) / 2.0
            } else {
                (go_max(a.x, b.x) + go_min(a.right(), b.right())) / 2.0
            };
            match direction {
                0 => [
                    Point {
                        x: mid,
                        y: a.bottom(),
                    },
                    Point { x: mid, y: b.y },
                ],
                4 => [
                    Point { x: mid, y: a.y },
                    Point {
                        x: mid,
                        y: b.bottom(),
                    },
                ],
                -2 => [
                    Point {
                        x: a.right(),
                        y: mid,
                    },
                    Point { x: b.x, y: mid },
                ],
                2 => [
                    Point { x: a.x, y: mid },
                    Point {
                        x: b.right(),
                        y: mid,
                    },
                ],
                _ => unreachable!("source cardinal direction"),
            }
        };
        let alt_inputs = (!diagonal && !grouped).then_some(([a, b], centers, direction));
        Self {
            straight,
            diagonals,
            alt_inputs,
            grouped,
        }
    }

    pub(super) fn corner(&self) -> Option<Point> {
        self.diagonals.map(|paths| paths[0][0][1])
    }

    pub(super) fn obstruction_turns(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        replacements: [usize; 2],
        endpoints: [Box; 2],
        poll: &ScoringPoll<'_>,
        scan: ObstructionScan<'_>,
    ) -> Result<u8, Cancelled> {
        let mut diagonal_blocks = [false; 2];
        let mut best_blocked = false;
        let mut alternatives: Option<Option<AlternativeRoutes>> = None;
        let mut alternate_blocked = self.alt_inputs.is_none();
        let mut inspect_normalized = |obstacle: NormalizedObstacle| {
            if !best_blocked {
                best_blocked = if let Some(diagonals) = self.diagonals {
                    for (blocked, path) in diagonal_blocks.iter_mut().zip(diagonals) {
                        if !*blocked
                            && path
                                .into_iter()
                                .any(|segment| obstacle.blocks_segment(segment))
                        {
                            *blocked = true;
                        }
                    }
                    diagonal_blocks.into_iter().all(|blocked| blocked)
                } else {
                    obstacle.blocks_segment(self.straight)
                };
            }
            if best_blocked && !alternate_blocked {
                let alt = alternatives.get_or_insert_with(|| {
                    self.alt_inputs
                        .and_then(|(ep, centers, dir)| AlternativeRoutes::new(ep, centers, dir))
                });
                alternate_blocked = alt
                    .as_mut()
                    .is_none_or(|paths| paths.blocked_by_normalized(obstacle));
            }
            best_blocked && alternate_blocked
        };
        match scan {
            ObstructionScan::Direct(scratch) => {
                arena.scan_edge_obstructions(
                    view,
                    replacements,
                    endpoints,
                    poll,
                    scratch,
                    |obstacle| {
                        NormalizedObstacle::from_box(obstacle).is_some_and(&mut inspect_normalized)
                    },
                )?;
            }
            ObstructionScan::Sweep(scratch, mover_and_edge) => {
                scratch.scan(
                    arena,
                    mover_and_edge,
                    replacements,
                    endpoints,
                    poll,
                    inspect_normalized,
                )?;
            }
        }
        Ok(if !best_blocked {
            0
        } else if self.grouped {
            2
        } else if self.diagonals.is_some()
            || alternatives.as_ref().is_some_and(Option::is_some) && !alternate_blocked
        {
            1
        } else {
            2
        })
    }
}

impl AlternativeRoutes {
    fn new(mut endpoints: [Box; 2], mut centers: [Point; 2], direction: i8) -> Option<Self> {
        let horizontal = direction.abs() == 2;
        // The source handles Bottom and Right with the corresponding opposite
        // branch after swapping both endpoints.
        if matches!(direction, 2 | 4) {
            endpoints.swap(0, 1);
            centers.swap(0, 1);
        }
        let [ac, bc] = centers;
        let bounds = |area: Box| {
            if horizontal {
                [area.y, area.bottom()]
            } else {
                [area.x, area.right()]
            }
        };
        let [[start_a, end_a], [start_b, end_b]] = endpoints.map(bounds);
        let start_delta = (start_a - start_b).abs();
        let end_delta = (end_a - end_b).abs();
        if !(start_delta > SIDE_EDGE_SPACING || end_delta > SIDE_EDGE_SPACING) {
            return None;
        }
        let low = go_min(start_a, start_b);
        let high = go_max(end_a, end_b);
        let at = |across, center: Point| {
            if horizontal {
                Point {
                    x: center.x,
                    y: across,
                }
            } else {
                Point {
                    x: across,
                    y: center.y,
                }
            }
        };
        let path = |side, order, inward_at_b| {
            let a = at(side, ac);
            let b = at(side, bc);
            match order {
                Some(Ordering::Less) => {
                    let end = if inward_at_b { [b, bc] } else { [bc, b] };
                    Some([[a, b], end])
                }
                Some(Ordering::Greater) => Some([[ac, a], [b, a]]),
                _ => None,
            }
        };
        let smaller_lane = source_mul_add((go_max(start_a, start_b) - low).abs(), 0.5, low);
        let larger_lane = source_mul_add(-(go_min(end_a, end_b) - high).abs(), 0.5, high);
        let starts_close = start_delta <= SIDE_EDGE_SPACING;
        Some(Self {
            paths: [
                path(smaller_lane, start_a.partial_cmp(&start_b), !horizontal),
                path(larger_lane, end_b.partial_cmp(&end_a), false),
            ],
            blocked: [
                starts_close,
                !starts_close && end_delta <= SIDE_EDGE_SPACING,
            ],
        })
    }

    fn blocked_by_normalized(&mut self, obstacle: NormalizedObstacle) -> bool {
        for (blocked, path) in self.blocked.iter_mut().zip(self.paths) {
            if !*blocked && let Some(path) = path {
                *blocked = path
                    .into_iter()
                    .any(|segment| obstacle.blocks_segment(segment));
            }
        }
        self.blocked.into_iter().all(|blocked| blocked)
    }
}

#[derive(Clone, Copy)]
struct NormalizedObstacle {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

impl NormalizedObstacle {
    #[inline]
    fn from_box(area: Box) -> Option<Self> {
        let (mut left, mut right) = (area.x, area.right());
        let (mut top, mut bottom) = (area.y, area.bottom());
        if left > right {
            std::mem::swap(&mut left, &mut right);
        }
        if top > bottom {
            std::mem::swap(&mut top, &mut bottom);
        }
        if left.is_nan() || right.is_nan() || top.is_nan() || bottom.is_nan() {
            return None;
        }
        Some(Self {
            left,
            right,
            top,
            bottom,
        })
    }

    #[inline]
    fn from_fixed(fixed: FixedObstacle) -> Option<Self> {
        if fixed.finite {
            Some(Self {
                left: fixed.min_x,
                right: fixed.max_x,
                top: fixed.min_y,
                bottom: fixed.max_y,
            })
        } else {
            Self::from_box(fixed.area)
        }
    }

    #[inline]
    fn blocks_segment(self, [first, second]: Segment) -> bool {
        segment_intersects_normalized_box(
            first,
            second,
            self.left,
            self.right,
            self.top,
            self.bottom,
        )
    }
}

pub(super) enum ObstructionScan<'a> {
    Direct(&'a mut ObstructionScratch),
    Sweep(&'a mut ObstructionScratch, [usize; 2]),
}

#[derive(Clone, Copy)]
struct FixedObstacle {
    area: Box,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    finite: bool,
}

enum SweepObstacle {
    Fixed(FixedObstacle),
    Moving(usize),
}

#[derive(Default)]
pub(super) struct ObstructionScratch {
    ancestry: [ScoringAncestry; 2],
    keys: Vec<Option<usize>>,
    edges: Vec<SweepEntry>,
}

#[derive(Default)]
struct SweepEntry {
    built: bool,
    has_moving: bool,
    obstacles: Vec<SweepObstacle>,
}

impl ObstructionScratch {
    pub(super) fn reset_for_pool(&mut self) -> bool {
        if self.keys.capacity() > MAX_RETAINED_ENTRIES
            || self.edges.capacity() > MAX_RETAINED_ENTRIES
            || self
                .edges
                .iter()
                .map(|edge| edge.obstacles.capacity())
                .sum::<usize>()
                > MAX_RETAINED_ENTRIES
        {
            return false;
        }
        self.keys.clear();
        for chain in &mut self.ancestry {
            chain.reset_for_pool();
        }
        // Keep the initialized backing rows for reuse, including rows that
        // this evaluation did not need. Every such row counted above.
        for edge in &mut self.edges {
            edge.built = false;
            edge.has_moving = false;
            edge.obstacles.clear();
        }
        true
    }

    fn scan(
        &mut self,
        arena: &GraphArena,
        [mover, edge]: [usize; 2],
        replacements: [usize; 2],
        endpoints: [Box; 2],
        poll: &ScoringPoll<'_>,
        mut inspect: impl FnMut(NormalizedObstacle) -> bool,
    ) -> Result<(), Cancelled> {
        if self.edges.len() <= edge {
            self.edges.resize_with(edge + 1, SweepEntry::default);
        }
        let entry = &mut self.edges[edge];
        if !entry.built {
            let view = arena.node_state[mover]
                .graph
                .expect("source mover has a live view");
            let source = ObstructionScope::new(arena, replacements, &mut self.keys);
            let mut has_moving = false;
            for key in source.keys {
                for &slot in source.members(arena, view, key) {
                    if !source.allows(arena, slot) || inside_endpoint(arena, replacements, slot) {
                        continue;
                    }
                    if arena.is_descendant_of(slot, mover) {
                        has_moving = true;
                        entry.obstacles.push(SweepObstacle::Moving(slot));
                    } else if let Some(area) = arena
                        .node_box(slot)
                        .expect("source obstacle is a live node")
                    {
                        let x0 = area.x;
                        let x1 = area.right();
                        let y0 = area.y;
                        let y1 = area.bottom();
                        let finite =
                            x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite();
                        entry.obstacles.push(SweepObstacle::Fixed(FixedObstacle {
                            area,
                            min_x: x0.min(x1),
                            max_x: x0.max(x1),
                            min_y: y0.min(y1),
                            max_y: y0.max(y1),
                            finite,
                        }));
                    }
                }
            }
            entry.has_moving = has_moving;
            entry.built = true;
        }
        let envelope = obstruction_envelope(endpoints);
        let obstacles = &entry.obstacles;
        if !entry.has_moving {
            if let Some([[ex0, ex1], [ey0, ey1]]) = envelope {
                for (index, obstacle) in obstacles.iter().enumerate() {
                    poll.at(index)?;
                    let SweepObstacle::Fixed(fixed) = *obstacle else {
                        continue;
                    };
                    if fixed.finite
                        && (fixed.max_x < ex0
                            || fixed.min_x > ex1
                            || fixed.max_y < ey0
                            || fixed.min_y > ey1)
                    {
                        continue;
                    }
                    if let Some(normalized) = NormalizedObstacle::from_fixed(fixed)
                        && inspect(normalized)
                    {
                        return Ok(());
                    }
                }
            } else {
                for (index, obstacle) in obstacles.iter().enumerate() {
                    poll.at(index)?;
                    let SweepObstacle::Fixed(fixed) = *obstacle else {
                        continue;
                    };
                    if let Some(normalized) = NormalizedObstacle::from_fixed(fixed)
                        && inspect(normalized)
                    {
                        return Ok(());
                    }
                }
            }
            return Ok(());
        }
        for (index, obstacle) in obstacles.iter().enumerate() {
            poll.at(index)?;
            let normalized = match *obstacle {
                SweepObstacle::Fixed(fixed) => {
                    if let Some([[ex0, ex1], [ey0, ey1]]) = envelope
                        && fixed.finite
                        && (fixed.max_x < ex0
                            || fixed.min_x > ex1
                            || fixed.max_y < ey0
                            || fixed.min_y > ey1)
                    {
                        continue;
                    }
                    NormalizedObstacle::from_fixed(fixed)
                }
                SweepObstacle::Moving(slot) => {
                    let Some(area) = arena
                        .node_box(slot)
                        .expect("source moving obstacle is a live node")
                    else {
                        continue;
                    };
                    if envelope.is_some_and(|limits| excludes(limits, area)) {
                        continue;
                    }
                    NormalizedObstacle::from_box(area)
                }
            };
            if let Some(normalized) = normalized
                && inspect(normalized)
            {
                return Ok(());
            }
        }
        Ok(())
    }
}

struct ObstructionScope<'a> {
    endpoints: [usize; 2],
    keys: &'a [Option<usize>],
    owner: Option<ViewId>,
    vessels: [Option<usize>; 2],
}

impl<'a> ObstructionScope<'a> {
    fn new(arena: &GraphArena, endpoints: [usize; 2], keys: &'a mut Vec<Option<usize>>) -> Self {
        let [first, second] = endpoints;
        let first_parent = arena.owning_container(first);
        let second_parent = arena.owning_container(second);
        keys.clear();
        if first_parent == second_parent {
            let mut parent = first_parent;
            loop {
                if keys.contains(&parent) {
                    break;
                }
                keys.push(parent);
                let Some(slot) = parent else {
                    break;
                };
                parent = arena.owning_container(slot);
            }
        } else {
            let ancestors: Vec<_> =
                std::iter::successors(first_parent, |&node| arena.owning_container(node)).collect();
            let shared = std::iter::successors(second_parent, |&node| arena.owning_container(node))
                .find(|node| ancestors.contains(node));
            for initial in [first_parent, second_parent] {
                let mut parent = initial;
                loop {
                    if keys.contains(&parent) {
                        break;
                    }
                    keys.push(parent);
                    let Some(slot) = parent else {
                        break;
                    };
                    parent = arena.owning_container(slot);
                    if parent == shared {
                        break;
                    }
                }
            }
        }
        Self {
            endpoints,
            keys,
            owner: arena.node_state[first].graph,
            vessels: endpoints.map(|endpoint| {
                arena.node_state[endpoint]
                    .cluster
                    .and_then(|cluster| arena.cluster_records[cluster.0].vessel)
            }),
        }
    }

    fn members<'g>(&self, arena: &'g GraphArena, view: ViewId, key: &Option<usize>) -> &'g [usize] {
        arena.containers(view).get(key).map_or(&[], Vec::as_slice)
    }

    fn allows(&self, arena: &GraphArena, obstacle: usize) -> bool {
        let [first, second] = self.endpoints;
        !arena.is_descendant_of(first, obstacle)
            && !arena.is_descendant_of(second, obstacle)
            && self.allows_owner(arena, obstacle)
    }

    fn allows_owner(&self, arena: &GraphArena, obstacle: usize) -> bool {
        arena.node_state[obstacle].graph == self.owner
            && !(arena.node_state[obstacle].is_cluster_vessel
                && self.vessels.contains(&Some(obstacle)))
    }
}

fn inside_endpoint(arena: &GraphArena, [first, second]: [usize; 2], obstacle: usize) -> bool {
    arena.is_descendant_of(obstacle, first) || arena.is_descendant_of(obstacle, second)
}

impl GraphArena {
    fn scan_edge_obstructions(
        &self,
        view: ViewId,
        replacements: [usize; 2],
        endpoints: [Box; 2],
        poll: &ScoringPoll<'_>,
        scratch: &mut ObstructionScratch,
        mut inspect: impl FnMut(Box) -> bool,
    ) -> Result<(), Cancelled> {
        let envelope = obstruction_envelope(endpoints);
        let source = ObstructionScope::new(self, replacements, &mut scratch.keys);
        let ancestry = &mut scratch.ancestry;
        for (chain, node) in ancestry.iter_mut().zip(replacements) {
            chain.capture(self, node);
        }
        for (group, key) in source.keys.iter().enumerate() {
            poll.at(group)?;
            for (index, &obstacle) in source.members(self, view, key).iter().enumerate() {
                poll.at(index)?;
                let Some(area) = self
                    .node_box(obstacle)
                    .expect("source obstacle is a live node")
                else {
                    continue;
                };
                if envelope.is_some_and(|limits| excludes(limits, area))
                    || ancestry
                        .iter()
                        .any(|chain| chain.contains(self, Some(obstacle)))
                    || !source.allows_owner(self, obstacle)
                    || inside_endpoint(self, replacements, obstacle)
                {
                    continue;
                }
                if inspect(area) {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

#[inline]
fn obstruction_envelope([a, b]: [Box; 2]) -> Option<[[f64; 2]; 2]> {
    let ax0 = a.x;
    let ax1 = a.right();
    let ay0 = a.y;
    let ay1 = a.bottom();
    let bx0 = b.x;
    let bx1 = b.right();
    let by0 = b.y;
    let by1 = b.bottom();
    const BOUND: f64 = f64::MAX / 8.0;
    if ax0.abs() <= BOUND
        && ax1.abs() <= BOUND
        && ay0.abs() <= BOUND
        && ay1.abs() <= BOUND
        && bx0.abs() <= BOUND
        && bx1.abs() <= BOUND
        && by0.abs() <= BOUND
        && by1.abs() <= BOUND
    {
        Some([
            [
                ax0.min(ax1).min(bx0.min(bx1)),
                ax0.max(ax1).max(bx0.max(bx1)),
            ],
            [
                ay0.min(ay1).min(by0.min(by1)),
                ay0.max(ay1).max(by0.max(by1)),
            ],
        ])
    } else {
        None
    }
}

#[inline]
fn excludes([x, y]: [[f64; 2]; 2], area: Box) -> bool {
    let x0 = area.x;
    let x1 = area.right();
    let y0 = area.y;
    let y1 = area.bottom();
    x0.is_finite()
        && x1.is_finite()
        && y0.is_finite()
        && y1.is_finite()
        && ((x0 < x[0] && x1 < x[0])
            || (x0 > x[1] && x1 > x[1])
            || (y0 < y[0] && y1 < y[0])
            || (y0 > y[1] && y1 > y[1]))
}

pub(super) fn box_center(area: Box) -> Point {
    Point {
        x: source_mul_add(area.width, 0.5, area.x),
        y: source_mul_add(area.height, 0.5, area.y),
    }
}

pub(super) fn box_distance(first: Box, second: Box) -> f64 {
    let x = interval_gap([first.x, first.right()], [second.x, second.right()]);
    let y = interval_gap([first.y, first.bottom()], [second.y, second.bottom()]);
    if x == 0.0 {
        y.abs()
    } else if y == 0.0 {
        x.abs()
    } else {
        source_mul_add(y, y, x * x).sqrt()
    }
}

pub(super) fn placement_box_distance(first: Box, second: Box) -> f64 {
    let a = box_center(first);
    let b = box_center(second);
    let x = (a.x - b.x).abs() / (first.width + second.width);
    let y = (a.y - b.y).abs() / (first.height + second.height);
    box_distance(first, second) + go_min(x, y) / 20.0
}

#[cfg(test)]
mod scratch_tests;
