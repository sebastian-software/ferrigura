// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/combine.go.

mod bounds;
pub(super) mod labels;
mod nears;
pub(super) mod proof;
mod snapshot;
#[cfg(test)]
mod tests;

use super::{GraphArena, ViewId};
use crate::geometry::Box;
use crate::layout_graph::geometry::{go_max, go_min};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};
use crate::{Error, Point, go_sort};
use snapshot::CombineJournal;

const STAGE: &str = "CombineSubgraphs";
const PADDING: f64 = 20.0;
const SQUARE_DAMPENER: f64 = 0.5;
const CONTAINER_PADDING: f64 = 60.0;
const ORIGIN: Point = Point { x: 0.0, y: 0.0 };

impl GraphArena {
    /// Arranges positioned component views in Go area order and gives ownership
    /// of their nodes to a new view sharing the master's graph entities.
    pub(crate) fn combine_subgraphs(
        &mut self,
        master: ViewId,
        graphs: &[ViewId],
        ancestor_obstacles: &[Box],
        cancellation: Cancellation<'_>,
    ) -> Result<ViewId, Error> {
        self.combine_subgraphs_observed(master, graphs, ancestor_obstacles, cancellation, |_, _| {})
    }

    fn combine_subgraphs_observed(
        &mut self,
        master: ViewId,
        graphs: &[ViewId],
        ancestor_obstacles: &[Box],
        cancellation: Cancellation<'_>,
        observed: impl FnOnce(i64, Option<i64>),
    ) -> Result<ViewId, Error> {
        self.validate_combination_views(master, graphs, cancellation, STAGE)
            .map_err(|error| error.into_layout_error())?;
        let mut work = combine_guard(cancellation)?;
        let mut snapshot_work = None;
        let result = (|| {
            let mut journal = CombineJournal::capture(
                self,
                master,
                graphs,
                cancellation,
                &mut work,
                &mut snapshot_work,
            )?;
            let combined = journal.combined;
            if !graphs.is_empty() {
                let mut placement = CombinePlacement::new(master, combined, ancestor_obstacles);
                placement.pack(journal.arena, graphs, journal.has_nears, &mut work)?;
            }
            journal.complete = true;
            Ok(combined)
        })();
        observed(work.used(), snapshot_work);
        result
    }
}

struct CombinePlacement<'a> {
    master: ViewId,
    combined: ViewId,
    obstacles: &'a [Box],
    bounds: [Point; 2],
    corners: Vec<Point>,
}

impl<'a> CombinePlacement<'a> {
    fn new(master: ViewId, combined: ViewId, obstacles: &'a [Box]) -> Self {
        Self {
            master,
            combined,
            obstacles,
            bounds: [
                Point {
                    x: f64::INFINITY,
                    y: f64::INFINITY,
                },
                Point {
                    x: f64::NEG_INFINITY,
                    y: f64::NEG_INFINITY,
                },
            ],
            corners: Vec::new(),
        }
    }

    fn pack(
        &mut self,
        arena: &mut GraphArena,
        mut graphs: &[ViewId],
        has_nears: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let first = graphs[0];
        if arena
            .view(first)
            .nodes
            .iter()
            .any(|&node| arena.ordered_graph.nodes[node].fixed_top_left.is_some())
        {
            graphs = &graphs[1..];
            self.bounds = arena.source_graph_bounds(first, true)?;
            self.append_graph(arena, first, None, work)?;
            self.add_corners(ORIGIN, self.bounds[1]);
        }

        let mut order: Vec<_> = (0..graphs.len()).collect();
        if graphs.len() > 1 {
            let areas = graphs
                .iter()
                .map(|&view| arena.source_graph_area(view))
                .collect::<Result<Vec<_>, _>>()?;
            go_sort::sort(&mut order, |a, b| areas[a] > areas[b]);
        }
        work.finish().map_err(WorkError::into_layout_error)?;
        let compact_corners = self.compact_corners(arena, graphs.len(), work)?;
        for index in order {
            step(work)?;
            let graph = graphs[index];
            let bounds = arena.combine_graph_bounds(graph, compact_corners)?;
            let (near_points, near_center) =
                if has_nears && !arena.view(self.combined).nodes.is_empty() {
                    arena.component_near_candidates(
                        self.master,
                        graph,
                        self.combined,
                        bounds[0],
                        work,
                    )?
                } else {
                    (Vec::new(), None)
                };
            let (best, corner) = self.best_candidate(
                arena,
                graph,
                bounds,
                (&near_points, near_center),
                has_nears,
                work,
            )?;
            if let Some(corner) = corner.filter(|&corner| corner < self.corners.len()) {
                self.corners.swap_remove(corner);
            }
            let delta = subtract(best, bounds[0]);
            self.append_graph(arena, graph, Some(delta), work)?;
            let min = translate(bounds[0], delta);
            let max = translate(bounds[1], delta);
            self.bounds[0].x = go_min(self.bounds[0].x, min.x);
            self.bounds[0].y = go_min(self.bounds[0].y, min.y);
            self.bounds[1].x = go_max(self.bounds[1].x, max.x);
            self.bounds[1].y = go_max(self.bounds[1].y, max.y);
            self.add_corners(min, max);
        }
        work.finish().map_err(WorkError::into_layout_error)
    }

    fn compact_corners(
        &self,
        arena: &GraphArena,
        count: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let containers = arena.containers(self.master);
        if count > 1
            && let Some([frame]) = containers.get(&None).map(Vec::as_slice)
            && let Some(children) = containers
                .get(&Some(*frame))
                .filter(|children| children.len() == count)
        {
            work.add(children.len() as i64)
                .map_err(WorkError::into_layout_error)?;
            return Ok(arena.needs_automatic_caption_room(*frame, children));
        }
        Ok(false)
    }

    fn best_candidate(
        &self,
        arena: &mut GraphArena,
        graph: ViewId,
        [min, max]: [Point; 2],
        (near_points, near_center): (&[Point], Option<Point>),
        has_nears: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<(Point, Option<usize>), Error> {
        let mut best = ORIGIN;
        let mut corner = None;
        let mut min_overlaps = usize::MAX;
        let mut min_distance = f64::INFINITY;
        let mut min_cost = f64::INFINITY;
        for (index, &point) in self.corners.iter().chain(near_points).enumerate() {
            step(work)?;
            let Some(overlaps) =
                self.candidate_overlaps(arena, graph, subtract(point, min), work)?
            else {
                continue;
            };
            if overlaps > min_overlaps {
                continue;
            }
            let mut width = go_max(self.bounds[1].x, point.x + (max.x - min.x));
            let mut height = go_max(self.bounds[1].y, point.y + (max.y - min.y));
            if has_nears {
                width -= go_min(self.bounds[0].x, point.x);
                height -= go_min(self.bounds[0].y, point.y);
            }
            let difference = width - height;
            let cost = source_mul_add(width, height, difference * difference * SQUARE_DAMPENER);
            let distance = near_center.map_or(0.0, |center| {
                let delta = subtract(point, center);
                source_mul_add(delta.y, delta.y, delta.x * delta.x)
            });
            if overlaps < min_overlaps
                || distance < min_distance
                || (distance == min_distance && cost < min_cost)
            {
                best = point;
                corner = Some(index);
                min_overlaps = overlaps;
                min_distance = distance;
                min_cost = cost;
            }
        }
        Ok((best, corner))
    }

    fn candidate_overlaps(
        &self,
        arena: &mut GraphArena,
        graph: ViewId,
        delta: Point,
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<usize>, Error> {
        let mut ancestor_overlaps = 0;
        for index in 0..arena.view(graph).nodes.len() {
            step(work)?;
            let node = arena.view(graph).nodes[index];
            arena.move_node_with_children(node, delta)?;
            let mut collides = false;
            for &other in &arena.view(self.combined).nodes {
                step(work)?;
                if arena.nodes_overlap(node, other)? {
                    collides = true;
                    break;
                }
            }
            if !collides && !self.obstacles.is_empty() {
                let area = arena.node_box(node)?.ok_or(Error::InvalidGraph)?;
                for &obstacle in self.obstacles {
                    step(work)?;
                    if obstacle.x == -CONTAINER_PADDING && obstacle.y == -CONTAINER_PADDING {
                        continue;
                    }
                    if area.x < obstacle.right()
                        && area.right() > obstacle.x
                        && area.y < obstacle.bottom()
                        && area.bottom() > obstacle.y
                    {
                        ancestor_overlaps += 1;
                    }
                }
            }
            arena.move_node_with_children(
                node,
                Point {
                    x: -delta.x,
                    y: -delta.y,
                },
            )?;
            if collides {
                return Ok(None);
            }
        }
        Ok(Some(ancestor_overlaps))
    }

    fn append_graph(
        &self,
        arena: &mut GraphArena,
        graph: ViewId,
        delta: Option<Point>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        for index in 0..arena.view(graph).nodes.len() {
            step(work)?;
            let node = arena.view(graph).nodes[index];
            if let Some(delta) = delta {
                arena.move_node_with_children(node, delta)?;
            }
            self.append_node(arena, node);
            for child in arena.all_descendants(self.master, Some(node), true) {
                step(work)?;
                self.append_node(arena, child);
            }
        }
        for index in 0..arena.view(graph).edges.len() {
            step(work)?;
            let edge = arena.view(graph).edges[index];
            if let Some(delta) = delta
                && let Some(route) = arena.edge_routes.get_mut(&edge)
            {
                for point in route {
                    step(work)?;
                    *point = translate(*point, delta);
                }
            }
            let edges = &mut arena.view_mut(self.combined).edges;
            if !edges.contains(&edge) {
                edges.push(edge);
            }
        }
        Ok(())
    }

    fn append_node(&self, arena: &mut GraphArena, node: usize) {
        arena.view_mut(self.combined).nodes.push(node);
        arena.node_state[node].graph = Some(self.combined);
    }

    fn add_corners(&mut self, min: Point, max: Point) {
        self.corners.extend([
            Point { x: max.x, y: min.y },
            max,
            Point { x: min.x, y: max.y },
            Point {
                x: max.x + PADDING,
                y: min.y,
            },
            Point {
                x: max.x + PADDING,
                y: max.y,
            },
            Point {
                x: min.x,
                y: max.y + PADDING,
            },
        ]);
    }
}

fn subtract(a: Point, b: Point) -> Point {
    Point {
        x: a.x - b.x,
        y: a.y - b.y,
    }
}

fn translate(a: Point, b: Point) -> Point {
    Point {
        x: a.x + b.x,
        y: a.y + b.y,
    }
}

fn source_mul_add(a: f64, b: f64, c: f64) -> f64 {
    // Go's ARM64 compiler fuses these candidate-coordinate and score expressions.
    if cfg!(target_arch = "aarch64") {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

fn combine_guard(cancellation: Cancellation<'_>) -> Result<WorkGuard<'_>, Error> {
    WorkGuard::new(cancellation, STAGE, MAX_ENGINE_WORK_UNITS).map_err(WorkError::into_layout_error)
}

fn step(work: &mut WorkGuard<'_>) -> Result<(), Error> {
    work.step().map_err(WorkError::into_layout_error)
}
