// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,node,work_batch}.go.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::thread::LocalKey;

use super::snapshot::placement_transaction::ExistingOverlaps;
use super::{GraphArena, NodeState, ViewId};
use crate::fast_hash::FastHashSet;
use crate::{
    Error, Point,
    geometry::Box,
    layout_graph::{
        Shape,
        geometry::{boxes_overlap, go_max, segment_intersects_box},
        scratch::{MAX_RETAINED_ENTRIES, Scratch, ScratchLease},
    },
    limits::{WorkError, WorkGuard},
    ovg_seed::D2ShapeKind,
};

pub(super) const NODE_GAP: i64 = 20;
pub(super) const CONNECTED_NODE_GAP: i64 = 60;
const TABLE_NODE_GAP: i64 = 120;
pub(super) const MAX_SAFE_DELTA: f64 = 500.0;
const MAX_LINEAR_EXCEPTIONS: usize = 16;

#[derive(Default)]
struct OverlapExceptions {
    nodes: FastHashSet<usize>,
}

thread_local! {
    static OVERLAP_EXCEPTIONS: Cell<Option<OverlapExceptions>> = const { Cell::new(None) };
}

impl Scratch for OverlapExceptions {
    fn pool() -> &'static LocalKey<Cell<Option<Self>>> {
        &OVERLAP_EXCEPTIONS
    }

    fn reset_for_pool(&mut self) -> bool {
        if self.nodes.capacity() > MAX_RETAINED_ENTRIES {
            return false;
        }
        self.nodes.clear();
        true
    }
}

enum IndexedExceptions {
    Pooled(ScratchLease<OverlapExceptions>),
    Temporary(FastHashSet<usize>),
}

impl IndexedExceptions {
    fn new(exceptions: &[usize]) -> Self {
        if exceptions.len() > MAX_RETAINED_ENTRIES {
            return Self::Temporary(exceptions.iter().copied().collect());
        }
        let mut scratch = ScratchLease::<OverlapExceptions>::new();
        scratch.nodes.extend(exceptions.iter().copied());
        Self::Pooled(scratch)
    }

    fn contains(&self, node: &usize) -> bool {
        match self {
            Self::Pooled(scratch) => scratch.nodes.contains(node),
            Self::Temporary(nodes) => nodes.contains(node),
        }
    }
}

impl GraphArena {
    /// Tests a proposed position in this view's node order with source clearance.
    pub(crate) fn would_overlap_with_work_guard(
        &self,
        view: ViewId,
        node: usize,
        point: Point,
        exceptions: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        self.would_overlap_with_pairwise_work_guard(view, node, point, exceptions, None, work)
    }

    pub(super) fn would_overlap_with_pairwise_work_guard(
        &self,
        view: ViewId,
        node: usize,
        point: Point,
        exceptions: &[usize],
        pairs: Option<&HashMap<usize, HashSet<usize>>>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let record = self
            .ordered_graph
            .nodes
            .get(node)
            .ok_or(Error::InvalidGraph)?;
        let pairs = pairs.and_then(ExistingOverlaps::from_near_map);
        self.overlaps_with_dimensions(
            view,
            node,
            Box {
                x: point.x,
                y: point.y,
                width: record.width,
                height: record.height,
            },
            exceptions,
            |other| {
                pairs
                    .as_ref()
                    .is_some_and(|set| set.contains(node, other, false))
            },
            work,
        )
    }

    /// Proposed bounds can differ from the node's actual size. The gap still
    /// uses the actual node size, as does Go's orientationAtPoint.
    /// Callers supply the pairwise exception row for this node.
    pub(crate) fn overlaps_with_dimensions(
        &self,
        view: ViewId,
        node: usize,
        candidate: Box,
        exceptions: &[usize],
        pairwise_exceptions: impl Fn(usize) -> bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        self.ordered_graph
            .nodes
            .get(node)
            .ok_or(Error::InvalidGraph)?;
        let indexed_exceptions =
            (exceptions.len() > MAX_LINEAR_EXCEPTIONS).then(|| IndexedExceptions::new(exceptions));
        let mut units = i64::try_from(exceptions.len()).map_err(|_| Error::InvalidGraph)?;
        let result = self.overlap_scan(
            view,
            node,
            candidate,
            |other| {
                pairwise_exceptions(other)
                    || indexed_exceptions
                        .as_ref()
                        .map_or_else(|| exceptions.contains(&other), |set| set.contains(&other))
            },
            &mut units,
        );
        // One concrete Go WorkGuard flushes all work before returning any scan
        // result, including an invariant error, and only finishes on a miss.
        if units != 0 {
            work.add(units).map_err(WorkError::into_layout_error)?;
        }
        if !result? {
            work.finish().map_err(WorkError::into_layout_error)?;
            return Ok(false);
        }
        Ok(true)
    }

    /// Pairwise spacing used by CombineGraphs after moving the source node.
    pub(crate) fn nodes_overlap(&self, node: usize, other: usize) -> Result<bool, Error> {
        let candidate = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
        self.node_overlaps_at(node, other, origin(candidate))
    }

    pub(crate) fn node_overlaps_at(
        &self,
        node: usize,
        other: usize,
        point: Point,
    ) -> Result<bool, Error> {
        let record = self
            .ordered_graph
            .nodes
            .get(node)
            .ok_or(Error::InvalidGraph)?;
        let candidate = Box {
            x: point.x,
            y: point.y,
            width: record.width,
            height: record.height,
        };
        let other_box = self.node_box(other)?.ok_or(Error::InvalidGraph)?;
        let gap = self.node_gap_counted(node, other, point, &mut 0)?;
        Ok(boxes_overlap(candidate, other_box, gap as f64))
    }

    fn overlap_scan(
        &self,
        view: ViewId,
        node: usize,
        candidate: Box,
        exempt: impl Fn(usize) -> bool,
        units: &mut i64,
    ) -> Result<bool, Error> {
        for &other in &self.view(view).nodes {
            *units += 1;
            if node == other {
                continue;
            }
            let Some(other_box) = self.node_box(other)? else {
                continue;
            };
            if candidate.x > other_box.right() + MAX_SAFE_DELTA
                || candidate.right() + MAX_SAFE_DELTA < other_box.x
                || candidate.y > other_box.bottom() + MAX_SAFE_DELTA
                || candidate.bottom() + MAX_SAFE_DELTA < other_box.y
                || exempt(other)
            {
                continue;
            }
            let gap = self.node_gap_counted(node, other, origin(candidate), units)? as f64;
            if candidate.x < other_box.right() + gap
                && candidate.right() + gap > other_box.x
                && candidate.y < other_box.bottom() + gap
                && candidate.bottom() + gap > other_box.y
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn source_node_passes_through(
        &self,
        node: usize,
        first: Point,
        second: Point,
    ) -> Result<bool, Error> {
        let bounds = self
            .node_box(node)?
            .map(|body| [[body.x, body.right()], [body.y, body.bottom()]]);
        Ok(segment_intersects_box(Some(first), Some(second), bounds))
    }

    pub(super) fn node_box(&self, node: usize) -> Result<Option<Box>, Error> {
        let record = self
            .ordered_graph
            .nodes
            .get(node)
            .ok_or(Error::InvalidGraph)?;
        Ok(self.node_state[node].top_left.map(|point| Box {
            x: point.x,
            y: point.y,
            width: record.width,
            height: record.height,
        }))
    }

    pub(super) fn node_gap_counted(
        &self,
        node: usize,
        other: usize,
        point: Point,
        units: &mut i64,
    ) -> Result<i64, Error> {
        let record = &self.ordered_graph.nodes[node];
        let node_spacing = self.source_node_spacing(node);
        self.node_gap_counted_with(
            node,
            &node_spacing,
            Box {
                x: point.x,
                y: point.y,
                width: record.width,
                height: record.height,
            },
            other,
            self.node_box(other)?,
            units,
        )
    }

    /// Validates `node`'s incident edges and returns the maximum spacing any
    /// plain-spacing neighbor can require.
    pub(super) fn plain_max_gap(&self, node: usize) -> Result<f64, Error> {
        let record = &self.ordered_graph.nodes[node];
        let nodes = self.ordered_graph.nodes.len();
        let edges = &self.ordered_graph.edges;
        let mut max_gap = CONNECTED_NODE_GAP;
        for &slot in &record.incident_edges {
            let edge = edges.get(slot).ok_or(Error::InvalidGraph)?;
            if edge.from >= nodes || edge.to >= nodes {
                return Err(Error::InvalidGraph);
            }
            max_gap = max_gap
                .max(go_int(edge.min_width))
                .max(go_int(edge.min_height));
        }
        Ok(max_gap as f64)
    }

    pub(super) fn node_gap_counted_with(
        &self,
        node: usize,
        node_spacing: &SourceNodeSpacing,
        node_box: Box,
        other: usize,
        other_box: Option<Box>,
        units: &mut i64,
    ) -> Result<i64, Error> {
        let record = &self.ordered_graph.nodes[node];
        let nodes = self.ordered_graph.nodes.len();
        let edges = &self.ordered_graph.edges;
        let mut connected = false;
        let mut edge_gaps = [i64::MIN; 2];
        for &slot in &record.incident_edges {
            *units += 1;
            let edge = edges.get(slot).ok_or(Error::InvalidGraph)?;
            if edge.from >= nodes || edge.to >= nodes {
                return Err(Error::InvalidGraph);
            }
            let adjacent = if edge.from == node {
                edge.to
            } else {
                edge.from
            };
            if adjacent == other {
                connected = true;
                edge_gaps[0] = edge_gaps[0].max(go_int(edge.min_width));
                edge_gaps[1] = edge_gaps[1].max(go_int(edge.min_height));
            }
        }

        if node_spacing.plain && self.is_plain_spacing(other) {
            if !connected {
                return Ok(NODE_GAP);
            }
            let horizontal = CONNECTED_NODE_GAP.max(edge_gaps[0]);
            let vertical = CONNECTED_NODE_GAP.max(edge_gaps[1]);
            if horizontal == vertical {
                return Ok(horizontal);
            }
            let facing = other_box.map_or(Facing::default(), |other| {
                Facing::at(origin(node_box), [node_box.width, node_box.height], other)
            });
            return Ok(match (facing.horizontal, facing.vertical) {
                (None, Some(_)) => vertical,
                (Some(_), None) => horizontal,
                _ => horizontal.min(vertical),
            });
        }

        let other_spacing = self.source_node_spacing(other);
        Ok(SourceNodeSpacing::gap(
            node_spacing,
            &other_spacing,
            connected,
            edge_gaps,
            node_box,
            other_box,
        ))
    }

    #[inline]
    pub(super) fn is_plain_spacing(&self, node: usize) -> bool {
        let state = &self.node_state[node];
        state.raw_loop_offsets.is_none()
            && state.loop_offsets.is_none()
            && state.margin == [0.0; 4]
            && !self.is_table_shape(node)
    }

    #[inline]
    fn is_table_shape(&self, node: usize) -> bool {
        match self.node_state[node].source_shape {
            Some(shape) => shape == D2ShapeKind::Table,
            None => self.ordered_graph.nodes[node].shape == Shape::Table,
        }
    }

    pub(crate) fn source_node_spacing(&self, node: usize) -> SourceNodeSpacing {
        let state = &self.node_state[node];
        let margin = state.margin;
        let table = self.is_table_shape(node);
        let loop_offsets = if state.raw_loop_offsets.is_none() && state.loop_offsets.is_none() {
            None
        } else {
            state.loop_offset_values().and_then(|offsets| {
                offsets
                    .iter()
                    .any(Option::is_some)
                    .then(|| offsets.map(Option::unwrap_or_default))
            })
        };
        let plain = !table && loop_offsets.is_none() && margin == [0.0; 4];
        SourceNodeSpacing {
            margin,
            loop_offsets,
            table,
            plain,
        }
    }
}

impl NodeState {
    pub(super) fn cardinal_loop_offsets(&self) -> [f64; 4] {
        self.raw_loop_offsets.as_ref().map_or_else(
            || self.loop_offsets.unwrap_or_default(),
            |offsets| [7, 4, 5, 6].map(|side| offsets[side].unwrap_or_default()),
        )
    }

    pub(super) fn loop_offset_values(&self) -> Option<[Option<f64>; 9]> {
        if let Some(offsets) = &self.raw_loop_offsets {
            return Some(**offsets);
        }
        self.loop_offsets.map(|[left, top, right, bottom]| {
            [
                Some(go_max(left, top)),
                Some(go_max(right, top)),
                Some(go_max(left, bottom)),
                Some(go_max(right, bottom)),
                Some(top),
                Some(right),
                Some(bottom),
                Some(left),
                None,
            ]
        })
    }
}

/// Directional clearance computed by Prepare and read by native placement.
#[derive(Clone, Copy)]
pub(crate) struct SourceNodeSpacing {
    margin: [f64; 4],
    loop_offsets: Option<[f64; 9]>,
    table: bool,
    pub(super) plain: bool,
}

impl SourceNodeSpacing {
    pub(crate) fn candidate_gap(
        bodies: [Self; 2],
        connected: bool,
        minimum: [f64; 2],
        candidate: Box,
        other: Box,
    ) -> f64 {
        Self::gap(
            &bodies[0],
            &bodies[1],
            connected,
            minimum.map(go_int),
            candidate,
            Some(other),
        ) as f64
    }

    fn gap(
        first: &Self,
        second: &Self,
        connected: bool,
        edge_gaps: [i64; 2],
        candidate: Box,
        other: Option<Box>,
    ) -> i64 {
        let gap = if connected {
            CONNECTED_NODE_GAP
        } else {
            NODE_GAP
        };
        let horizontal = (if first.table || second.table {
            TABLE_NODE_GAP
        } else {
            gap
        })
        .max(edge_gaps[0]);
        let vertical = gap.max(edge_gaps[1]);
        if horizontal == vertical
            && first.loop_offsets.is_none()
            && second.loop_offsets.is_none()
            && first.margin == [0.0; 4]
            && second.margin == [0.0; 4]
        {
            return horizontal;
        }

        let facing = other.map_or(Facing::default(), |other| {
            Facing::at(
                origin(candidate),
                [candidate.width, candidate.height],
                other,
            )
        });
        let opposite = facing.opposite();
        let loop_gap = NODE_GAP
            .wrapping_add(loop_clearance(first.loop_offsets, opposite))
            .wrapping_add(loop_clearance(second.loop_offsets, facing));
        let first_margin = margin(first.margin, opposite);
        let second_margin = margin(second.margin, facing);
        let horizontal = horizontal
            .max(loop_gap)
            .max(first_margin[0].wrapping_add(second_margin[0]));
        let vertical = vertical
            .max(loop_gap)
            .max(first_margin[1].wrapping_add(second_margin[1]));
        match (facing.horizontal, facing.vertical) {
            (None, Some(_)) => vertical,
            (Some(_), None) => horizontal,
            _ => horizontal.min(vertical),
        }
    }
}

fn origin(area: Box) -> Point {
    Point {
        x: area.x,
        y: area.y,
    }
}

#[derive(Clone, Copy)]
pub(super) enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    const fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Right => Self::Left,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
        }
    }

    const fn offset_index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Top => 1,
            Self::Right => 2,
            Self::Bottom => 3,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Facing {
    pub(super) horizontal: Option<Side>,
    pub(super) vertical: Option<Side>,
}

impl Facing {
    pub(super) fn at(point: Point, [width, height]: [f64; 2], other: Box) -> Self {
        let vertical = if point.y + height < other.y {
            Some(Side::Top)
        } else if other.bottom() < point.y {
            Some(Side::Bottom)
        } else {
            None
        };
        let left = point.x + width < other.x;
        let right = other.right() < point.x;
        // In the vertical case Go tests left first, including on raw boxes
        // whose sizes make both comparisons true.
        let horizontal = if left && (vertical.is_some() || !right) {
            Some(Side::Left)
        } else if right {
            Some(Side::Right)
        } else {
            None
        };
        Self {
            horizontal,
            vertical,
        }
    }

    fn opposite(self) -> Self {
        Self {
            horizontal: self.horizontal.map(Side::opposite),
            vertical: self.vertical.map(Side::opposite),
        }
    }
}

fn margin(spacing: [f64; 4], facing: Facing) -> [i64; 2] {
    let get = |side: Side| go_int(spacing[side.offset_index()]);
    [
        facing.horizontal.map_or(0, get),
        facing.vertical.map_or(0, get),
    ]
}

fn loop_clearance(offsets: Option<[f64; 9]>, facing: Facing) -> i64 {
    let Some(offsets) = offsets else {
        return 0;
    };
    // Go orientation order: diagonals, cardinal sides, and NONE.
    let orientation = match (facing.horizontal, facing.vertical) {
        (Some(Side::Left), Some(Side::Top)) => 0,
        (Some(Side::Right), Some(Side::Top)) => 1,
        (Some(Side::Left), Some(Side::Bottom)) => 2,
        (Some(Side::Right), Some(Side::Bottom)) => 3,
        (None, Some(Side::Top)) => 4,
        (Some(Side::Right), None) => 5,
        (None, Some(Side::Bottom)) => 6,
        (Some(Side::Left), None) => 7,
        (None, None) => 8,
        _ => unreachable!("opposite orientations cannot occupy the same axis"),
    };
    go_int(offsets[orientation])
}

#[allow(clippy::cast_possible_truncation)]
fn go_int(value: f64) -> i64 {
    // The source uses int for clearances. The raw x86-64 conversion also
    // returns MinInt for non-finite input or positive overflow.
    #[cfg(target_arch = "x86_64")]
    if !value.is_finite() || value >= 9_223_372_036_854_775_808.0 {
        return i64::MIN;
    }
    value as i64
}

pub(super) fn box_orientation(first: Option<Box>, second: Option<Box>) -> Option<i8> {
    let (first, second) = (first?, second?);
    let facing = Facing::at(
        Point {
            x: first.x,
            y: first.y,
        },
        [first.width, first.height],
        second,
    );
    facing_compass(facing)
}

pub(super) fn facing_compass(facing: Facing) -> Option<i8> {
    let horizontal = match facing.horizontal {
        Some(Side::Left) => -1,
        Some(Side::Right) => 1,
        _ => 0,
    };
    match facing.vertical {
        Some(Side::Top) => Some(horizontal),
        Some(Side::Bottom) => Some(if horizontal == -1 { -3 } else { 4 - horizontal }),
        _ if horizontal != 0 => Some(horizontal * 2),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
