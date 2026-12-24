// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{optimizer_spatial_index,optimizer_work}.go.

use super::*;
use crate::limits::Cancellation;

mod nearest;
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{SourceUnoccupiedCase, source_unoccupied_checkpoints};
mod scan_table;
pub(crate) use nearest::NearestPlacement;
use scan_table::ScanTable;

const MIN_INTERVAL_INDEX_NODES: usize = 96;
const POLL_STRIDE: u32 = 32;

#[derive(Clone, Copy)]
struct Bounds {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

#[derive(Clone, Copy)]
struct Entry {
    graph_index: usize,
    bounds: Bounds,
}

#[derive(Clone, Copy)]
struct OccupancySlot {
    point: Point,
    graph_index: usize,
}

#[derive(Default)]
pub(crate) struct OptimizerSpatialIndex {
    view: Option<ViewId>,
    node_count: usize,
    occupancy_usable: bool,
    spatial_usable: bool,
    entries: Vec<Entry>,
    max_right: Vec<f64>,
    candidates: Vec<usize>,
    occupied: Vec<Option<OccupancySlot>>,
    scan_table: ScanTable,
    /// The view and the node whose obstacles `scan_table` holds as they stand.
    scan_table_for: Option<(ViewId, usize)>,
    signal_poll: bool,
    polls: u32,
}

impl OptimizerSpatialIndex {
    pub(crate) fn start_pass(&mut self, cancellation: Cancellation<'_>) {
        self.signal_poll = matches!(cancellation, Cancellation::Signal(_));
        self.polls = 0;
    }

    pub(super) fn counted_for(&self, arena: &GraphArena, view: ViewId, node: usize) -> bool {
        self.view == Some(view)
            && arena.node_state[node].graph == Some(view)
            && self.node_count == arena.view(view).nodes.len()
            && self.occupancy_usable
            && !self.spatial_usable
            && arena
                .view(view)
                .nodes
                .iter()
                .all(|&node| node < arena.node_state.len())
    }

    /// Whether the last [`Self::closest_unoccupied`] left a table of the obstacles around `node`
    /// for the moves that follow it. The table holds while nothing else in the view moves.
    pub(super) fn take_obstacles(&mut self, arena: &GraphArena, view: ViewId, node: usize) -> bool {
        let state = &arena.node_state[node];
        self.scan_table_for.take() == Some((view, node))
            && !state.is_container
            && !state.is_cluster_vessel
            && !arena.sequences(view).contains_key(&node)
    }

    pub(super) fn count_movement_check(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        node: usize,
        point: Point,
        obstacles_known: bool,
        location: &'static str,
    ) -> Option<(bool, u64)> {
        if !finite(point) {
            return None;
        }
        if obstacles_known {
            if arena.node_state[node].top_left == Some(point) {
                return Some((true, 0));
            }
            // The step that `is_occupied` charges.
            if self.lookup(point).is_some() {
                return Some((false, 1));
            }
            let scan = self.scan_table.scan(arena, point);
            if scan.complete {
                return Some((!scan.overlaps, 1 + scan.units));
            }
        }
        let mut counted = OptimizationWorkGuard::uncancellable(location, u64::MAX);
        let old_polls = self.polls;
        let outcome = self.can_move(arena, view, node, point, &mut counted);
        self.polls = old_polls;
        outcome.ok().map(|allowed| (allowed, counted.used()))
    }

    pub(crate) fn rebuild(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let nodes = &arena.view(view).nodes;
        if nodes.len() > MAX_NODES {
            return Err(Error::WorkLimit.into());
        }
        self.scan_table_for = None;
        self.view = Some(view);
        self.node_count = nodes.len();
        self.occupancy_usable = true;
        self.spatial_usable = nodes.len() >= MIN_INTERVAL_INDEX_NODES;
        self.entries.clear();
        self.candidates.clear();
        self.occupied.clear();
        self.occupied
            .resize((2 * nodes.len()).next_power_of_two().max(16), None);
        for (graph_index, &node) in nodes.iter().enumerate() {
            work.step()?;
            let state = arena.node_state.get(node).ok_or(Error::InvalidGraph)?;
            let Some(point) = state.top_left else {
                continue;
            };
            if !finite(point) {
                self.occupancy_usable = false;
                self.spatial_usable = false;
                continue;
            }
            self.insert(point, graph_index);
            if !self.spatial_usable {
                continue;
            }
            let body = &arena.ordered_graph.nodes[node];
            if !finite_box(point, body.width, body.height) {
                self.spatial_usable = false;
                continue;
            }
            self.entries.push(Entry {
                graph_index,
                bounds: Bounds {
                    left: point.x,
                    top: point.y,
                    right: point.x + body.width,
                    bottom: point.y + body.height,
                },
            });
        }
        if self.spatial_usable && !self.entries.is_empty() {
            work.add_sort(self.entries.len() as i64)?;
            self.entries.sort_unstable_by(|a, b| {
                (if a.bounds.left == b.bounds.left {
                    std::cmp::Ordering::Equal
                } else {
                    a.bounds.left.total_cmp(&b.bounds.left)
                })
                .then_with(|| a.graph_index.cmp(&b.graph_index))
            });
            self.max_right.resize(4 * self.entries.len(), 0.0);
            self.build_max_right(1, 0, self.entries.len());
        }
        self.finish(work)?;
        Ok(())
    }

    pub(crate) fn is_occupied(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        point: Point,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Option<usize>, GuardedOptimizerError> {
        let nodes = &arena.view(view).nodes;
        if self.view != Some(view)
            || self.node_count != nodes.len()
            || !self.occupancy_usable
            || !finite(point)
        {
            return Ok(arena.optimizer_first_occupied(view, point, work)?);
        }
        work.step()?;
        let found = self
            .lookup(point)
            .map(|index| nodes.get(index).copied().ok_or(Error::InvalidGraph))
            .transpose()?;
        self.finish(work)?;
        Ok(found)
    }

    pub(crate) fn can_move(
        &mut self,
        arena: &GraphArena,
        main_view: ViewId,
        node: usize,
        point: Point,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        let state = arena.node_state.get(node).ok_or(Error::InvalidGraph)?;
        if state.graph.is_none() {
            return Err(Error::InvalidGraph.into());
        }
        if state.top_left == Some(point) {
            return Ok(true);
        }
        if state.is_container
            || state.is_cluster_vessel
            || arena.sequences(main_view).contains_key(&node)
        {
            return Ok(arena.optimizer_can_move(node, point, true, work)?);
        }
        if self.is_occupied(arena, main_view, point, work)?.is_some() {
            return Ok(false);
        }
        Ok(!self.does_overlap(arena, node, point, &[], work)?)
    }

    pub(crate) fn does_overlap(
        &mut self,
        arena: &GraphArena,
        node: usize,
        point: Point,
        exceptions: &[usize],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        let view = arena.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        let nodes = &arena.view(view).nodes;
        if nodes.len() > MAX_NODES || exceptions.len() > MAX_NODES {
            return Err(Error::WorkLimit.into());
        }
        let body = &arena.ordered_graph.nodes[node];
        if self.view != Some(view)
            || self.node_count != nodes.len()
            || !self.spatial_usable
            || !finite_box(point, body.width, body.height)
        {
            return Ok(arena.optimizer_does_overlap(node, point, exceptions, work)?);
        }
        let right = point.x + body.width;
        let bottom = point.y + body.height;
        self.query(
            Bounds {
                left: point.x - MAX_SAFE_DELTA,
                top: point.y - MAX_SAFE_DELTA,
                right: right + MAX_SAFE_DELTA,
                bottom: bottom + MAX_SAFE_DELTA,
            },
            work,
        )?;
        let node_box = crate::geometry::Box {
            x: point.x,
            y: point.y,
            width: body.width,
            height: body.height,
        };
        let mut cached_node_spacing = None;
        let mut cached_plain_max_gap = None;
        for &index in &self.candidates {
            work.step()?;
            let obstacle = nodes[index];
            if obstacle == node {
                continue;
            }
            let mut excluded = false;
            for &exception in exceptions {
                work.step()?;
                if exception == obstacle {
                    excluded = true;
                    break;
                }
            }
            if excluded {
                continue;
            }
            let Some(obstacle_box) = arena.node_box(obstacle)? else {
                continue;
            };
            work.add(body.incident_edges.len() as u64)?;
            let node_spacing =
                cached_node_spacing.get_or_insert_with(|| arena.source_node_spacing(node));
            if node_spacing.plain && arena.is_plain_spacing(obstacle) {
                let max_gap = match cached_plain_max_gap {
                    Some(gap) => gap,
                    None => {
                        let gap = arena.plain_max_gap(node)?;
                        cached_plain_max_gap = Some(gap);
                        gap
                    }
                };
                let obs_right = obstacle_box.right();
                let obs_bottom = obstacle_box.bottom();
                if !(point.x < obs_right + max_gap
                    && right + max_gap > obstacle_box.x
                    && point.y < obs_bottom + max_gap
                    && bottom + max_gap > obstacle_box.y)
                {
                    continue;
                }
                let min_gap = super::super::overlap::NODE_GAP as f64;
                if point.x < obs_right + min_gap
                    && right + min_gap > obstacle_box.x
                    && point.y < obs_bottom + min_gap
                    && bottom + min_gap > obstacle_box.y
                {
                    return Ok(true);
                }
            }
            let gap = arena.node_gap_counted_with(
                node,
                node_spacing,
                node_box,
                obstacle,
                Some(obstacle_box),
                &mut 0,
            )? as f64;
            if point.x < obstacle_box.right() + gap
                && right + gap > obstacle_box.x
                && point.y < obstacle_box.bottom() + gap
                && bottom + gap > obstacle_box.y
            {
                return Ok(true);
            }
        }
        self.finish(work)?;
        Ok(false)
    }

    fn finish(&mut self, work: &OptimizationWorkGuard<'_>) -> Result<(), OptimizationError> {
        if self.signal_poll {
            self.polls = self.polls.wrapping_add(1);
            if !self.polls.is_multiple_of(POLL_STRIDE) {
                return Ok(());
            }
        }
        work.finish()
    }

    fn insert(&mut self, point: Point, graph_index: usize) {
        let mask = self.occupied.len() - 1;
        let mut slot = (occupancy_hash(point) as usize) & mask;
        loop {
            match self.occupied[slot] {
                None => {
                    self.occupied[slot] = Some(OccupancySlot { point, graph_index });
                    return;
                }
                Some(entry) if entry.point == point => return,
                Some(_) => slot = (slot + 1) & mask,
            }
        }
    }

    fn lookup(&self, point: Point) -> Option<usize> {
        let mask = self.occupied.len() - 1;
        let mut slot = (occupancy_hash(point) as usize) & mask;
        loop {
            let entry = self.occupied[slot]?;
            if entry.point == point {
                return Some(entry.graph_index);
            }
            slot = (slot + 1) & mask;
        }
    }

    fn build_max_right(&mut self, index: usize, low: usize, high: usize) -> f64 {
        let value = if high - low == 1 {
            self.entries[low].bounds.right
        } else {
            let middle = low + (high - low) / 2;
            self.build_max_right(index * 2, low, middle)
                .max(self.build_max_right(index * 2 + 1, middle, high))
        };
        self.max_right[index] = value;
        value
    }

    fn query(
        &mut self,
        bounds: Bounds,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), OptimizationError> {
        self.candidates.clear();
        if self.spatial_usable && !self.entries.is_empty() {
            self.query_tree(1, 0, self.entries.len(), bounds, work)?;
            work.add_sort(self.candidates.len() as i64)?;
            self.candidates.sort_unstable();
        }
        self.finish(work)
    }

    fn query_tree(
        &mut self,
        index: usize,
        low: usize,
        high: usize,
        bounds: Bounds,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), OptimizationError> {
        work.step()?;
        if low >= high
            || self.max_right[index] < bounds.left
            || self.entries[low].bounds.left > bounds.right
        {
            return Ok(());
        }
        if high - low == 1 {
            let entry = self.entries[low];
            if entry.bounds.left <= bounds.right
                && entry.bounds.right >= bounds.left
                && entry.bounds.top <= bounds.bottom
                && entry.bounds.bottom >= bounds.top
            {
                self.candidates.push(entry.graph_index);
            }
            return Ok(());
        }
        let middle = low + (high - low) / 2;
        self.query_tree(index * 2, low, middle, bounds, work)?;
        self.query_tree(index * 2 + 1, middle, high, bounds, work)
    }
}

fn occupancy_hash(point: Point) -> u64 {
    let bits = |value: f64| if value == 0.0 { 0 } else { value.to_bits() };
    let mut hash = bits(point.x).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ bits(point.y).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    hash ^= hash >> 31;
    hash = hash.wrapping_mul(0x94D0_49BB_1331_11EB);
    hash ^ (hash >> 29)
}

fn finite(point: Point) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

fn finite_box(point: Point, width: f64, height: f64) -> bool {
    finite(point)
        && width.is_finite()
        && width >= 0.0
        && height.is_finite()
        && height >= 0.0
        && (point.x + width).is_finite()
        && (point.y + height).is_finite()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optimizer_occupancy_treats_signed_zero_as_equal() {
        let mut index = OptimizerSpatialIndex {
            occupied: vec![None; 16],
            ..Default::default()
        };
        index.insert(Point { x: 0.0, y: 30.0 }, 4);
        index.insert(Point { x: -0.0, y: 30.0 }, 9);
        assert_eq!(index.lookup(Point { x: -0.0, y: 30.0 }), Some(4));
        assert_eq!(index.lookup(Point { x: 10.0, y: 30.0 }), None);
    }
}
