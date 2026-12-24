// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg,ovg_resource,tuning}.go.

use super::{
    SourceOvgBuild, SourceRouteGuard,
    connection_sweep::{BOTTOM, LEFT, RIGHT, TOP},
    edge_fill::tight_bounds,
    fast_geometry::{NearScan, SegmentBox},
    intersections::{descends_counted, node_bounds},
    ports::SourceOvg,
};
use crate::fast_hash::FastHashSet;
use crate::layout_graph::geometry::Bounds;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::{Error, Point};

const PADDING: f64 = 20.0;
const PORT_CLEARANCE: f64 = 20.0;
const LAYERS: std::ops::RangeInclusive<u8> = 1..=3;

impl SourceOvg {
    pub(crate) fn bounds(
        &self,
        arena: &GraphArena,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Bounds, Error> {
        tight_bounds(arena, &self.inside, work, stage)
    }

    pub(crate) fn add_boundary_layers(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        [[left, right], [top, bottom]]: Bounds,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let near_nodes = NearScan::new(arena, &arena.view(view).nodes);
        for layer in LAYERS {
            work.step(stage)?;
            let offset = PADDING * f64::from(layer);
            // Go ranges over the slice length at the start of each layer.
            for index in 0..self.active.len() {
                work.step(stage)?;
                let Point { x, y } = self.vertices[self.active[index]].point;
                // At a corner the later horizontal condition wins.
                let candidate = if x == right {
                    Point { x: x + offset, y }
                } else if x == left {
                    Point { x: x - offset, y }
                } else if y == bottom {
                    Point { x, y: y + offset }
                } else if y == top {
                    Point { x, y: y - offset }
                } else {
                    continue;
                };
                self.add_independent_boundary_point(&near_nodes, candidate, work, stage)?;
            }
        }
        Ok(())
    }

    pub(crate) fn add_corners(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        [[left, right], [top, bottom]]: Bounds,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let near_nodes = NearScan::new(arena, &arena.view(view).nodes);
        for layer in LAYERS {
            work.step(stage)?;
            let offset = PADDING * f64::from(layer);
            let [left, right, top, bottom] =
                [left - offset, right + offset, top - offset, bottom + offset];
            for [x, y] in [[left, top], [right, top], [right, bottom], [left, bottom]] {
                self.add_independent_boundary_point(&near_nodes, Point { x, y }, work, stage)?;
            }
        }
        work.check()
    }

    fn add_independent_boundary_point(
        &mut self,
        near_nodes: &NearScan<'_>,
        point: Point,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let (near, steps) = near_nodes.counted(point)?;
        work.step_many(stage, steps)?;
        if !near {
            self.add_point(point, work, stage)?;
        }
        Ok(())
    }
}

impl SourceOvg {
    pub(super) fn add_port_boundary_connections(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        bounds: Bounds,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let rectangles = self
            .inside
            .iter()
            .map(|&owner| Ok((owner, SegmentBox::new(Some(node_bounds(arena, owner)?)))))
            .collect::<Result<Vec<_>, Error>>()?;
        let near_nodes = NearScan::new(arena, &arena.view(view).nodes);
        let owners = self.ordered_port_owners(arena);
        let mut seen = FastHashSet::default();
        // Every layer lies outside the rectangles, so the first one tells which rays are blocked
        // and what the test of each costs.
        let enclosed = rectangles.iter().all(|(_, area)| area.within(bounds));
        #[cfg(test)]
        let enclosed = enclosed && !work.literal_steps;
        let mut rays = Vec::new();
        for layer in LAYERS {
            work.step(stage)?;
            let mut ray = 0;
            let offset = PADDING * f64::from(layer);
            let [[left, right], [top, bottom]] = bounds;
            for &owner in &owners {
                work.step(stage)?;
                seen.clear();
                let mut added = false;
                for index in 0..self.ports[&owner].len() {
                    work.step(stage)?;
                    let port = self.ports[&owner][index];
                    if !seen.insert(port) {
                        continue;
                    }
                    let point = self.vertices[port].point;
                    for direction in self.port_directions(port, owner) {
                        work.step(stage)?;
                        for candidate in [
                            Point {
                                x: point.x,
                                y: top - offset,
                            },
                            Point {
                                x: point.x,
                                y: bottom + offset,
                            },
                            Point {
                                x: left - offset,
                                y: point.y,
                            },
                            Point {
                                x: right + offset,
                                y: point.y,
                            },
                        ] {
                            let (blocked, units) = rays.get(ray).copied().unwrap_or_else(|| {
                                let result = self.port_boundary_ray_blocked(
                                    arena,
                                    owner,
                                    point,
                                    candidate,
                                    direction,
                                    &rectangles,
                                );
                                if enclosed {
                                    rays.push(result);
                                }
                                result
                            });
                            ray += 1;
                            if blocked {
                                work.step_many(stage, units + 1)?;
                                continue;
                            }
                            let (near, additional) = near_nodes.counted(candidate)?;
                            work.step_many(stage, units + additional + 1)?;
                            if !near {
                                self.add_point(candidate, work, stage)?;
                                added = true;
                            }
                        }
                    }
                }
                if !added {
                    self.force_port_boundary_connections(owner, bounds, work, stage)?;
                }
            }
        }
        Ok(())
    }

    fn port_directions(&self, port: usize, owner: usize) -> impl Iterator<Item = u8> + use<> {
        let sides = self.vertices[port]
            .owners
            .iter()
            .find(|role| role.node == owner)
            .map_or(0, |role| role.sides);
        [TOP, RIGHT, BOTTOM, LEFT, 0]
            .into_iter()
            .filter(move |&side| {
                if sides == 0 {
                    side == 0
                } else {
                    sides & side != 0
                }
            })
    }

    fn port_boundary_ray_blocked(
        &self,
        arena: &GraphArena,
        owner: usize,
        from: Point,
        to: Point,
        direction: u8,
        rectangles: &[(usize, SegmentBox)],
    ) -> (bool, u64) {
        let mut steps = 0;
        for &(rectangle, bounds) in rectangles {
            steps += 1;
            let (passes, inspected) = self.segment_through_allowing_ports(
                rectangle,
                bounds,
                Some(from),
                Some(to),
                direction,
            );
            steps += inspected;
            if !passes {
                continue;
            }
            if arena.node_state[rectangle].is_container {
                let (descends, ancestry_steps) = descends_counted(arena, owner, rectangle);
                steps += ancestry_steps;
                if descends {
                    continue;
                }
            }
            return (true, steps);
        }
        (false, steps)
    }

    fn force_port_boundary_connections(
        &mut self,
        owner: usize,
        [[left, right], [top, bottom]]: Bounds,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let mut seen = FastHashSet::default();
        for index in 0..self.ports[&owner].len() {
            work.step(stage)?;
            let port = self.ports[&owner][index];
            if !seen.insert(port) {
                continue;
            }
            let Point { x, y } = self.vertices[port].point;
            for direction in self.port_directions(port, owner) {
                work.step(stage)?;
                let candidate = match direction {
                    TOP => Point {
                        x,
                        y: y - PORT_CLEARANCE,
                    },
                    BOTTOM => Point {
                        x,
                        y: y + PORT_CLEARANCE,
                    },
                    LEFT => Point {
                        x: x - PORT_CLEARANCE,
                        y,
                    },
                    RIGHT => Point {
                        x: x + PORT_CLEARANCE,
                        y,
                    },
                    _ => continue,
                };
                let slot = self.add_point(candidate, work, stage)?;
                let Point { x, y } = self.vertices[slot].point;
                for layer in LAYERS {
                    work.step(stage)?;
                    let padding = PADDING * f64::from(layer);
                    let pair = if direction == TOP || direction == BOTTOM {
                        [
                            Point {
                                x: left - padding,
                                y,
                            },
                            Point {
                                x: right + padding,
                                y,
                            },
                        ]
                    } else {
                        [
                            Point {
                                x,
                                y: top - padding,
                            },
                            Point {
                                x,
                                y: bottom + padding,
                            },
                        ]
                    };
                    for point in pair {
                        self.add_point(point, work, stage)?;
                    }
                }
            }
        }
        work.check()
    }
}
