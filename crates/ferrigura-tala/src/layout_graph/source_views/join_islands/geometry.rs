// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{hierarchy_access,node}.go.

use super::{GraphArena, IslandJoinGeometry, SharedJoinPositions, ViewId, box_center};
use crate::{
    Error, Point,
    layout_graph::bounds::bounding_box_values,
    limits::{WorkError, WorkGuard},
};

#[derive(Default)]
pub(super) struct SourceIslandGeometry<'a> {
    shared: Option<SharedJoinPositions<'a>>,
}

impl<'a> SourceIslandGeometry<'a> {
    pub(super) fn new(arena: &GraphArena, groups: &'a [&'a [usize]]) -> Result<Self, Error> {
        let shared = if groups.is_empty() {
            None
        } else {
            Some(SharedJoinPositions::new(arena, groups)?)
        };
        Ok(Self { shared })
    }
}

impl GraphArena {
    pub(crate) fn source_center_with_work_guard(
        &self,
        bodies: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<Point>, Error> {
        self.source_bounds_with_work_guard(bodies, work)
            .map(|bounds| bounds.map(box_center))
    }

    /// Join's Nodes.BoundingBoxWithWorkGuard accounts for peer label scans
    /// per outside label even when the shared bounding-box kernel reuses extrema.
    pub(crate) fn source_bounds_with_work_guard(
        &self,
        bodies: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<[Point; 2]>, Error> {
        let label_units = 2 * i64::try_from(bodies.len()).map_err(|_| Error::InvalidGraph)?;
        for &node in bodies {
            work.step().map_err(WorkError::into_layout_error)?;
            if self.node_state[node].top_left.is_none() {
                return Ok(None);
            }
            if self
                .label_position(node)
                .is_some_and(|p| (1..=12).contains(&p))
            {
                work.add(label_units)
                    .map_err(WorkError::into_layout_error)?;
            }
        }
        let (top_left, bottom_right) = bounding_box_values(bodies, |node| self.bounds_node(node))
            .map_err(|_| Error::InvalidGraph)?;
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok(Some([top_left, bottom_right]))
    }
}

impl IslandJoinGeometry for SourceIslandGeometry<'_> {
    fn bounds(
        &self,
        arena: &GraphArena,
        _: ViewId,
        bodies: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<[Point; 2], Error> {
        arena
            .source_bounds_with_work_guard(bodies, work)?
            .ok_or(Error::InvalidGraph)
    }

    fn center(
        &self,
        arena: &GraphArena,
        _: ViewId,
        bodies: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Point, Error> {
        arena
            .source_center_with_work_guard(bodies, work)?
            .ok_or(Error::InvalidGraph)
    }

    fn would_overlap(
        &self,
        arena: &GraphArena,
        view: ViewId,
        node: usize,
        candidate: Point,
        exempt: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        arena.would_overlap_with_work_guard(view, node, candidate, exempt, work)
    }

    fn translate(&self, arena: &mut GraphArena, node: usize, delta: Point) -> Result<(), Error> {
        if let Some(shared) = &self.shared {
            arena.move_node_with_children_by(node, delta, |arena, slot, delta| {
                let origin = arena.node_state[slot].top_left.expect("checked position");
                shared.set(
                    arena,
                    slot,
                    Some(Point {
                        x: origin.x + delta.x,
                        y: origin.y + delta.y,
                    }),
                );
            })
        } else {
            arena.move_node_with_children(node, delta)
        }
    }

    fn shared_positions(&self) -> Option<&SharedJoinPositions<'_>> {
        self.shared.as_ref()
    }
}
