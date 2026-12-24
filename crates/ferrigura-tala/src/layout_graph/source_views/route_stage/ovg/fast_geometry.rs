// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_fastpath.go.

use super::intersections::node_bounds;
use crate::layout_graph::geometry::{Bounds, segment_intersects_box};
use crate::layout_graph::source_views::GraphArena;
use crate::{Error, Point};

const NODE_CLEARANCE: f64 = 20.0;

#[derive(Clone, Copy)]
pub(super) struct SegmentBox(Option<Bounds>);

impl SegmentBox {
    pub(super) fn new(bounds: Option<Bounds>) -> Self {
        Self(bounds.and_then(|mut bounds| {
            for range in &mut bounds {
                if range[0] > range[1] {
                    range.swap(0, 1);
                }
                if range.iter().any(|value| value.is_nan()) {
                    return None;
                }
            }
            Some(bounds)
        }))
    }

    pub(super) fn within(self, outer: Bounds) -> bool {
        self.0.is_some_and(|inner| {
            inner
                .iter()
                .zip(outer)
                .all(|(inner, outer)| outer[0] <= inner[0] && inner[1] <= outer[1])
        })
    }

    pub(super) fn passes_through(self, first: Point, second: Point) -> bool {
        let Some([[left, right], [top, bottom]]) = self.0 else {
            return false;
        };
        if (first.x < left && second.x < left)
            || (first.x > right && second.x > right)
            || (first.y < top && second.y < top)
            || (first.y > bottom && second.y > bottom)
        {
            return false;
        }
        segment_intersects_box(Some(first), Some(second), self.0)
    }
}

pub(super) struct NearScan<'a> {
    arena: &'a GraphArena,
    nodes: &'a [usize],
    bounds: Option<Bounds>,
}

impl<'a> NearScan<'a> {
    pub(super) fn new(arena: &'a GraphArena, nodes: &'a [usize]) -> Self {
        Self {
            arena,
            nodes,
            bounds: near_union(arena, nodes),
        }
    }

    pub(super) fn counted(&self, point: Point) -> Result<(bool, u64), Error> {
        if self.bounds.is_some_and(|bounds| !contains(bounds, point)) {
            return Ok((false, self.nodes.len() as u64));
        }
        for (index, &node) in self.nodes.iter().enumerate() {
            if self.arena.node_state[node].is_container {
                continue;
            }
            if contains(near_box(node_bounds(self.arena, node)?), point) {
                return Ok((true, (index + 1) as u64));
            }
        }
        Ok((false, self.nodes.len() as u64))
    }
}

fn near_union(arena: &GraphArena, nodes: &[usize]) -> Option<Bounds> {
    let mut union: Option<Bounds> = None;
    for &node in nodes {
        if arena.node_state[node].is_container {
            continue;
        }
        let bounds = near_box(node_bounds(arena, node).ok()?);
        if !bounds.iter().all(|[start, end]| start <= end) {
            continue;
        }
        match &mut union {
            Some(union) => {
                for ([min, max], [start, end]) in union.iter_mut().zip(bounds) {
                    if start < *min {
                        *min = start;
                    }
                    if end > *max {
                        *max = end;
                    }
                }
            }
            None => union = Some(bounds),
        }
    }
    Some(union.unwrap_or([[1.0, 0.0]; 2]))
}

fn near_box([[left, right], [top, bottom]]: Bounds) -> Bounds {
    [
        [left - NODE_CLEARANCE, right + NODE_CLEARANCE],
        [top - NODE_CLEARANCE, bottom + NODE_CLEARANCE],
    ]
}

fn contains([[left, right], [top, bottom]]: Bounds, point: Point) -> bool {
    left <= point.x && point.x <= right && top <= point.y && point.y <= bottom
}
