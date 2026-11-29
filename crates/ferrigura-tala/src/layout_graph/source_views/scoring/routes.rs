// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length,obstruction_bounds}.go.

use std::cmp::Ordering;

use crate::layout_graph::scratch::MAX_RETAINED_ENTRIES;

use super::{GraphArena, ViewId, ancestry::ScoringAncestry, source_mul_add};
use crate::Point;
use crate::context::Cancelled;
use crate::geometry::Box;
use crate::layout_graph::geometry::{go_max, go_min, interval_gap, segment_intersects_box};
use crate::placement_cost::poll::ScoringPoll;

const SIDE_EDGE_SPACING: f64 = 40.0;

pub(super) struct EdgeRoute {
    straight: Segment,
    diagonals: Option<[BentRoute; 2]>,
    alternatives: Option<AlternativeRoutes>,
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
        let alternatives = (!diagonal && !grouped)
            .then(|| AlternativeRoutes::new([a, b], centers, direction))
            .flatten();
        Self {
            straight,
            diagonals,
            alternatives,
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
        let mut alternate_blocked = self.alternatives.is_none();
        let inspect = |obstacle| {
            if !best_blocked {
                best_blocked = if let Some(diagonals) = self.diagonals {
                    for (blocked, path) in diagonal_blocks.iter_mut().zip(diagonals) {
                        if !*blocked && path.into_iter().any(|segment| blocks(obstacle, segment)) {
                            *blocked = true;
                        }
                    }
                    diagonal_blocks.into_iter().all(|blocked| blocked)
                } else {
                    blocks(obstacle, self.straight)
                };
            }
            if best_blocked && !alternate_blocked {
                alternate_blocked = self
                    .alternatives
                    .as_mut()
                    .is_some_and(|paths| paths.blocked_by(obstacle));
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
                    inspect,
                )?;
            }
            ObstructionScan::Sweep(scratch, mover_and_edge) => {
                scratch.scan(
                    arena,
                    mover_and_edge,
                    replacements,
                    endpoints,
                    poll,
                    inspect,
                )?;
            }
        }
        Ok(if !best_blocked {
            0
        } else if self.grouped {
            2
        } else if self.diagonals.is_some() || self.alternatives.is_some() && !alternate_blocked {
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

    fn blocked_by(&mut self, obstacle: Box) -> bool {
        for (blocked, path) in self.blocked.iter_mut().zip(self.paths) {
            if !*blocked && let Some(path) = path {
                *blocked = path.into_iter().any(|segment| blocks(obstacle, segment));
            }
        }
        self.blocked.into_iter().all(|blocked| blocked)
    }
}

pub(super) enum ObstructionScan<'a> {
    Direct(&'a mut ObstructionScratch),
    Sweep(&'a mut ObstructionScratch, [usize; 2]),
}

enum SweepObstacle {
    Fixed { slot: usize, area: Box },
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
        mut inspect: impl FnMut(Box) -> bool,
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
            entry.obstacles.extend(
                source
                    .keys
                    .iter()
                    .flat_map(|key| source.members(arena, view, key))
                    .copied()
                    .filter(|&slot| source.allows(arena, slot))
                    .filter_map(|slot| {
                        if arena.is_descendant_of(slot, mover) {
                            Some(SweepObstacle::Moving(slot))
                        } else {
                            arena
                                .node_box(slot)
                                .expect("source obstacle is a live node")
                                .map(|area| SweepObstacle::Fixed { slot, area })
                        }
                    }),
            );
            entry.built = true;
        }
        let obstacles = &entry.obstacles;
        let envelope = obstruction_envelope(endpoints);
        for (index, obstacle) in obstacles.iter().enumerate() {
            poll.at(index)?;
            let (slot, area) = match *obstacle {
                SweepObstacle::Fixed { slot, area } => (slot, Some(area)),
                SweepObstacle::Moving(slot) => (
                    slot,
                    arena
                        .node_box(slot)
                        .expect("source moving obstacle is a live node"),
                ),
            };
            let Some(area) = area else {
                continue;
            };
            if envelope.is_some_and(|limits| excludes(limits, area))
                || inside_endpoint(arena, replacements, slot)
            {
                continue;
            }
            if inspect(area) {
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
        let ancestors: Vec<_> =
            std::iter::successors(first_parent, |&node| arena.owning_container(node)).collect();
        let shared = std::iter::successors(second_parent, |&node| arena.owning_container(node))
            .find(|node| ancestors.contains(node));
        keys.clear();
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

fn obstruction_envelope(endpoints: [Box; 2]) -> Option<[[f64; 2]; 2]> {
    let [a, b] = endpoints.map(|body| [[body.x, body.right()], [body.y, body.bottom()]]);
    let bound = f64::MAX / 8.0;
    a.into_iter()
        .chain(b)
        .flatten()
        .all(|value| value >= -bound && value <= bound)
        .then(|| {
            [0, 1].map(|axis| {
                [
                    go_min(
                        go_min(a[axis][0], a[axis][1]),
                        go_min(b[axis][0], b[axis][1]),
                    ),
                    go_max(
                        go_max(a[axis][0], a[axis][1]),
                        go_max(b[axis][0], b[axis][1]),
                    ),
                ]
            })
        })
}

fn excludes([x, y]: [[f64; 2]; 2], area: Box) -> bool {
    let [x0, x1, y0, y1] = [area.x, area.right(), area.y, area.bottom()];
    [x0, x1, y0, y1].into_iter().all(f64::is_finite)
        && ((x0 < x[0] && x1 < x[0])
            || (x0 > x[1] && x1 > x[1])
            || (y0 < y[0] && y1 < y[0])
            || (y0 > y[1] && y1 > y[1]))
}

fn blocks(area: Box, [first, second]: Segment) -> bool {
    segment_intersects_box(
        Some(first),
        Some(second),
        Some([[area.x, area.right()], [area.y, area.bottom()]]),
    )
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
