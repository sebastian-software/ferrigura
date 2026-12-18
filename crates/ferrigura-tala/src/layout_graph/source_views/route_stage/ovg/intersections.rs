// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg,ovg_fastpath,ovg_resource}.go.

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;
use std::sync::{Arc, PoisonError};

use crate::fast_hash::FastHashMap;

use super::{
    OvgResource, SourceOvgBuild, SourceRouteGuard, fast_geometry::SegmentBox, ports::SourceOvg,
};
use crate::layout_graph::geometry::Bounds;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::ovg_seed::point_key;
use crate::{Error, Point};

#[cfg(test)]
mod aligned_owner_tests;
#[cfg(test)]
mod index_tests;
mod parallel;
#[cfg(test)]
mod port_order_tests;

const CLEARANCE: f64 = 20.0;

impl SourceOvg {
    pub(crate) fn add_intersections(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let mut x_values = FastHashMap::default();
        let mut y_values = FastHashMap::default();
        for &slot in &self.active {
            work.step(stage)?;
            let vertex = &self.vertices[slot];
            let (x, y) = point_key(vertex.point);
            x_values.insert(x, vertex.point.x);
            y_values.insert(y, vertex.point.y);
        }
        self.add_rank_intersections(arena, view, x_values, y_values, work, stage)
    }

    pub(crate) fn add_rank_intersections<S: BuildHasher>(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        x_values: HashMap<u64, f64, S>,
        y_values: HashMap<u64, f64, S>,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let candidates = (x_values.len() as u64)
            .checked_mul(y_values.len() as u64)
            .ok_or(Error::WorkLimit)?;
        work.reserve(OvgResource::Candidates, candidates)?;
        work.reserve_work(stage, candidates)?;
        let xs = sorted_coordinates(x_values, work, stage)?;
        let ys = sorted_coordinates(y_values, work, stage)?;

        let active = &arena.view(view).nodes;
        let fixed_overlaps = self.fixed_overlaps(arena, view, work, stage)?;
        let index = PortIndex::new(self, arena, Some(active), &fixed_overlaps, work, stage)?;
        let proximity = source_proximity(arena, active, &xs, work, stage)?;
        let workers = parallel::worker_count(xs.len(), ys.len());
        self.add_intersection_candidates(arena, &xs, &ys, &index, &proximity, workers, work, stage)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn add_intersection_candidates(
        &mut self,
        arena: &GraphArena,
        xs: &[f64],
        ys: &[f64],
        index: &PortIndex,
        proximity: &[Vec<[f64; 2]>],
        workers: usize,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let evaluate = |column: usize, row: usize| {
            let point = Point {
                x: xs[column],
                y: ys[row],
            };
            index.intersection(arena, point, &proximity[column])
        };
        let results = if workers > 1 {
            parallel::evaluate_candidates(xs.len(), ys.len(), workers, evaluate)
        } else {
            None
        };
        if let Some(results) = &results {
            let additions = results.iter().filter(|&&result| result & 1 != 0).count();
            self.reserve_point_capacity(additions);
        }
        for (column, &x) in xs.iter().enumerate() {
            for (row, &y) in ys.iter().enumerate() {
                let (add, units) = match &results {
                    Some(results) => {
                        let result = results[column * ys.len() + row];
                        (result & 1 != 0, result >> 1)
                    }
                    None => evaluate(column, row),
                };
                work.step_many(stage, units)?;
                if add {
                    self.add_point(Point { x, y }, work, stage)?;
                }
            }
        }
        work.check()
    }
}

fn coordinate_key(value: f64) -> u64 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

fn sorted_coordinates<S: BuildHasher>(
    values: HashMap<u64, f64, S>,
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<Vec<f64>, Error> {
    let mut sorted = Vec::with_capacity(values.len());
    for value in values.into_values() {
        work.check()?;
        sorted.push(value);
    }
    work.reserve_sort(stage, sorted.len())?;
    sorted.sort_by(f64::total_cmp);
    Ok(sorted)
}

pub(super) fn source_proximity(
    arena: &GraphArena,
    active: &[usize],
    xs: &[f64],
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<Vec<Vec<[f64; 2]>>, Error> {
    let mut columns = Vec::with_capacity(xs.len());
    for &x in xs {
        work.step(stage)?;
        let mut near = Vec::new();
        for &node in active {
            work.step(stage)?;
            if arena.node_state[node].is_container {
                continue;
            }
            let [[left, right], [top, bottom]] = node_bounds(arena, node)?;
            if left - CLEARANCE <= x && x <= right + CLEARANCE {
                near.push([top - CLEARANCE, bottom + CLEARANCE]);
            }
        }
        columns.push(near);
    }
    work.check()?;
    Ok(columns)
}

#[derive(Default)]
struct Axis {
    coordinates: Vec<f64>,
    owners: Vec<usize>,
    blockers: Vec<(usize, SegmentBox)>,
}

pub(super) struct PortIndex {
    columns: FastHashMap<u64, Axis>,
    rows: FastHashMap<u64, Axis>,
    owners: Vec<Owner>,
}

struct Owner {
    slot: usize,
    bounds: Option<Bounds>,
    points: Vec<Point>,
}

struct AlignedOwners<'a>([&'a [usize]; 2]);

impl<'a> AlignedOwners<'a> {
    fn from_axes(axes: [Option<&'a Axis>; 2]) -> Self {
        Self(axes.map(|axis| axis.map_or(&[][..], |axis| axis.owners.as_slice())))
    }

    fn next<E>(&mut self, mut step: impl FnMut() -> Result<(), E>) -> Result<Option<usize>, E> {
        step()?;
        let Some(owner) = self.0.iter().filter_map(|list| list.first()).copied().min() else {
            return Ok(None);
        };
        for list in &mut self.0 {
            while list.first() == Some(&owner) {
                step()?;
                *list = &list[1..];
            }
        }
        Ok(Some(owner))
    }

    fn is_empty(&self) -> bool {
        self.0.iter().all(|list| list.is_empty())
    }
}

impl PortIndex {
    pub(super) fn new(
        ovg: &SourceOvg,
        arena: &GraphArena,
        blockers: Option<&[usize]>,
        fixed_overlaps: &HashSet<usize>,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Self, Error> {
        let slots = ovg.ordered_port_owners(arena);
        let mut columns = FastHashMap::<u64, Axis>::default();
        let mut rows = FastHashMap::<u64, Axis>::default();
        let mut owners = Vec::with_capacity(slots.len());
        for slot in slots {
            work.step(stage)?;
            let mut points = Vec::with_capacity(ovg.ports[&slot].len());
            let owner = owners.len();
            for &port in &ovg.ports[&slot] {
                work.step(stage)?;
                let point = ovg.vertices[port].point;
                let (x, y) = point_key(point);
                let column = columns.entry(x).or_default();
                column.coordinates.push(point.y);
                column.owners.push(owner);
                let row = rows.entry(y).or_default();
                row.coordinates.push(point.x);
                row.owners.push(owner);
                points.push(point);
            }
            // The raw index can use owner IDs and port coordinates before
            // there is a scene. A scene-backed index also needs the bounds.
            let bounds = if blockers.is_none() && arena.node_state[slot].top_left.is_none() {
                None
            } else {
                Some(node_bounds(arena, slot)?)
            };
            owners.push(Owner {
                slot,
                bounds,
                points,
            });
        }
        Self::sort_axes(&mut rows, work, stage)?;
        Self::sort_axes(&mut columns, work, stage)?;
        // With no obstacle source, Go skips even the per-axis work charge.
        if let Some(active) = blockers {
            Self::find_blockers(&mut columns, 0, arena, active, fixed_overlaps, work, stage)?;
            Self::find_blockers(&mut rows, 1, arena, active, fixed_overlaps, work, stage)?;
        }
        Ok(Self {
            columns,
            rows,
            owners,
        })
    }

    fn sort_axes(
        axes: &mut FastHashMap<u64, Axis>,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let mut lengths: Vec<_> = axes.values().map(|axis| axis.coordinates.len()).collect();
        lengths.sort_unstable();
        for length in lengths {
            work.reserve_sort(stage, length)?;
        }
        for axis in axes.values_mut() {
            axis.coordinates.sort_by(f64::total_cmp);
        }
        Ok(())
    }

    fn find_blockers(
        axes: &mut FastHashMap<u64, Axis>,
        orientation: usize,
        arena: &GraphArena,
        active: &[usize],
        fixed_overlaps: &HashSet<usize>,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        for (&coordinate, axis) in axes {
            work.step(stage)?;
            let coordinate = f64::from_bits(coordinate);
            for &node in active {
                work.step(stage)?;
                if arena.node_state[node].is_container || fixed_overlaps.contains(&node) {
                    continue;
                }
                let bounds = node_bounds(arena, node)?;
                let [first, second] = bounds[orientation];
                if first.min(second) <= coordinate && coordinate <= first.max(second) {
                    axis.blockers.push((node, SegmentBox::new(Some(bounds))));
                }
            }
        }
        Ok(())
    }

    fn intersection(
        &self,
        arena: &GraphArena,
        point: Point,
        near_nodes: &[[f64; 2]],
    ) -> (bool, u64) {
        let (x, y) = point_key(point);
        let column = self.columns.get(&x);
        let row = self.rows.get(&y);
        let (near_port, mut units) =
            coordinate_within(row.map_or(&[], |row| row.coordinates.as_slice()), point.x);
        if near_port {
            return (false, units);
        }
        let (near_port, more) = coordinate_within(
            column.map_or(&[], |axis| axis.coordinates.as_slice()),
            point.y,
        );
        units += more;
        if near_port {
            return (false, units);
        }
        let (near_node, more) = proximity_point_near(point.y, near_nodes);
        units += 1 + more; // Candidate inspection, then the indexed proximity query.
        if near_node {
            return (false, units);
        }
        let (unobstructed, more) = self.unobstructed(arena, point, [column, row], 2);
        (unobstructed, units + more)
    }

    fn unobstructed(
        &self,
        arena: &GraphArena,
        point: Point,
        aligned: [Option<&Axis>; 2],
        needed: usize,
    ) -> (bool, u64) {
        let mut aligned = AlignedOwners::from_axes(aligned);
        let initially_aligned = !aligned.is_empty();
        let mut touched = 0;
        let mut units = 0;
        loop {
            let owner = aligned
                .next(|| {
                    units += 1;
                    Ok::<(), std::convert::Infallible>(())
                })
                .unwrap();
            let Some(owner) = owner else {
                return (!initially_aligned, units);
            };
            let owner = &self.owners[owner];
            if self.direct_port(arena, owner, point, &mut units) {
                touched += 1;
                if touched == needed {
                    return (true, units);
                }
            }
        }
    }

    pub(super) fn one_direct_line(&self, arena: &GraphArena, point: Point) -> (bool, u64) {
        let (x, y) = point_key(point);
        self.unobstructed(arena, point, [self.columns.get(&x), self.rows.get(&y)], 1)
    }

    fn direct_port(
        &self,
        arena: &GraphArena,
        owner: &Owner,
        point: Point,
        units: &mut u64,
    ) -> bool {
        let state = &arena.node_state[owner.slot];
        let Some([[left, right], [top, bottom]]) = owner.bounds else {
            return false;
        };
        for &port in &owner.points {
            *units += 1;
            let along_x = port.x == point.x;
            let along_y = port.y == point.y;
            if (!along_x && !along_y)
                || (along_x && (port.x == left || port.x == right))
                || (along_y && (port.y == top || port.y == bottom))
            {
                continue;
            }
            let axis = if along_x {
                &self.columns[&coordinate_key(port.x)]
            } else {
                &self.rows[&coordinate_key(port.y)]
            };
            let blocked = axis.blockers.iter().any(|&(other, bounds)| {
                *units += 1;
                !(other == owner.slot
                    || state.invisible
                    || state.sequence.is_some()
                        && state.sequence == arena.node_state[other].sequence)
                    && bounds.passes_through(port, point)
            });
            if !blocked {
                return true;
            }
        }
        false
    }
}

fn proximity_point_near(y: f64, near_nodes: &[[f64; 2]]) -> (bool, u64) {
    let mut units = 1;
    for &[top, bottom] in near_nodes {
        units += 1;
        if top <= y && y <= bottom {
            return (true, units);
        }
    }
    (false, units)
}

fn coordinate_within(values: &[f64], coordinate: f64) -> (bool, u64) {
    let mut low = 0;
    let mut high = values.len();
    let mut work = 0;
    let threshold = coordinate - CLEARANCE;
    while low < high {
        work += 1;
        let middle = usize::midpoint(low, high);
        if values[middle] < threshold {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    (
        low < values.len() && values[low] <= coordinate + CLEARANCE,
        work,
    )
}

pub(super) fn node_bounds(arena: &GraphArena, slot: usize) -> Result<Bounds, Error> {
    let point = arena.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
    let body = &arena.ordered_graph.nodes[slot];
    Ok([
        [point.x, point.x + body.width],
        [point.y, point.y + body.height],
    ])
}

pub(super) struct FixedOverlapEntry {
    view: ViewId,
    active: Vec<usize>,
    overlaps: Arc<HashSet<usize>>,
}

impl SourceOvg {
    pub(super) fn fixed_overlaps(
        &self,
        arena: &GraphArena,
        view: ViewId,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Arc<HashSet<usize>>, Error> {
        self.fixed_overlaps_for(arena, view, &arena.view(view).nodes, work, stage)
    }

    pub(super) fn fixed_overlaps_for(
        &self,
        arena: &GraphArena,
        view: ViewId,
        active: &[usize],
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Arc<HashSet<usize>>, Error> {
        let mut cache = self
            .fixed_overlap_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for entry in cache.iter() {
            work.step(stage)?;
            if same_nodes(&entry.active, active, work, stage)? && entry.view == view {
                return Ok(Arc::clone(&entry.overlaps));
            }
        }
        let overlaps = Arc::new(source_fixed_overlaps(arena, active, work, stage)?);
        cache.push(FixedOverlapEntry {
            view,
            active: active.to_vec(),
            overlaps: Arc::clone(&overlaps),
        });
        Ok(overlaps)
    }
}

fn same_nodes(
    first: &[usize],
    second: &[usize],
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    if first.len() != second.len() {
        work.check()?;
        return Ok(false);
    }
    for (&a, &b) in first.iter().zip(second) {
        work.step(stage)?;
        if a != b {
            return Ok(false);
        }
    }
    work.check()?;
    Ok(true)
}

fn source_fixed_overlaps(
    arena: &GraphArena,
    active: &[usize],
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<HashSet<usize>, Error> {
    let mut fixed = Vec::new();
    for &node in active {
        work.step(stage)?;
        if has_fixed_ancestor(arena, node, work, stage)? {
            fixed.push(node);
        }
    }
    let mut overlaps = HashSet::new();
    for node in fixed {
        if overlaps.contains(&node) {
            continue;
        }
        let [[left, right], [top, bottom]] = node_bounds(arena, node)?;
        for &other in active {
            work.step(stage)?;
            let below_other = descends(arena, node, other, work, stage)?;
            let above_other = descends(arena, other, node, work, stage)?;
            if node == other || below_other || above_other {
                continue;
            }
            let [[next_left, next_right], [next_top, next_bottom]] = node_bounds(arena, other)?;
            if left < next_right && right > next_left && top < next_bottom && bottom > next_top {
                overlaps.insert(node);
                if has_fixed_ancestor(arena, other, work, stage)? {
                    overlaps.insert(other);
                }
                break;
            }
        }
    }
    Ok(overlaps)
}

fn has_fixed_ancestor(
    arena: &GraphArena,
    node: usize,
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    let mut current = Some(node);
    while let Some(node) = current {
        work.step(stage)?;
        if arena.ordered_graph.nodes[node].fixed_top_left.is_some() {
            return Ok(true);
        }
        current = arena.owning_container(node);
    }
    Ok(false)
}

fn descends(
    arena: &GraphArena,
    descendant: usize,
    ancestor: usize,
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    arena.is_source_route_descendant_with(descendant, ancestor, || work.step(stage))
}

pub(super) fn descends_counted(
    arena: &GraphArena,
    descendant: usize,
    ancestor: usize,
) -> (bool, u64) {
    let mut steps = 0;
    let descendant = arena
        .is_source_route_descendant_with(descendant, ancestor, || {
            steps += 1;
            Ok(())
        })
        .expect("counting ancestry steps cannot fail");
    (descendant, steps)
}

#[cfg(test)]
mod fastpath_tests {
    use super::*;

    #[test]
    fn source_ovg_parallel_candidate_evaluation_reports_panics() {
        let arena = crate::layout_graph::source_views::tests::arena(0, &[]);
        let index = PortIndex {
            columns: FastHashMap::default(),
            rows: FastHashMap::default(),
            owners: Vec::new(),
        };
        let xs = [0.0, 5.0];
        let ys = [0.0, 5.0];
        let evaluate = |x, y| index.intersection(&arena, Point { x: xs[x], y: ys[y] }, &[]);
        let raw_near_nodes = [None, Some(None::<Point>)];
        let failed = parallel::evaluate_candidates(2, 2, 2, |x, y| {
            if let Some(raw_position) = raw_near_nodes[x] {
                raw_position.expect("positioned proximity node");
            }
            evaluate(x, y)
        });
        assert!(failed.is_none());
        let results = parallel::evaluate_candidates(2, 2, 2, evaluate).unwrap();
        assert_eq!(results, vec![3 << 1 | 1; 4]);
        println!("TALA_OVG_FASTPATH parallel 4 7 7 7 7");
    }
}
