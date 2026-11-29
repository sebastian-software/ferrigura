// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/compaction.go.

use super::{AxisGeometry, GraphArena, Range, ViewId, compaction_floor, guard};
use crate::{
    Error, Point,
    limits::{Cancellation, WorkError},
};

const MAX_CANDIDATE_COUNT: usize = 30_003;

pub(super) struct CandidateMoves<'a, 'c> {
    pub(super) geometry: AxisGeometry,
    pub(super) factor: f64,
    pub(super) incoming: &'a [usize],
    pub(super) cancellation: Cancellation<'c>,
}

impl GraphArena {
    pub(super) fn compaction_candidates(
        &self,
        view: ViewId,
        node: usize,
        floor_decrease: i32,
        options: CandidateMoves<'_, '_>,
    ) -> Result<Vec<Point>, Error> {
        let mut work = guard(options.cancellation, "CompactionCandidates")?;
        let axis = options.geometry;
        let nearest =
            if let Some(slot) = self.nearest_compaction_predecessor(axis, options.incoming)? {
                slot
            } else {
                self.furthest_behind_compaction(view, axis)?
            };
        let anchor = self.compaction_box(nearest)?;
        let body = self.compaction_box(node)?;
        let position = Point {
            x: body.x,
            y: body.y,
        };
        let gap = self.node_gap_counted(node, nearest, position, &mut 0)?;
        let cell = self.view(view).cell_size;
        let mut floor = compaction_floor(
            axis.along(anchor),
            axis.include_sizes,
            cell,
            options.factor,
            gap,
        )?;
        let scale = if axis.include_sizes { cell } else { 1.0 };

        if axis.along(anchor).start == axis.along(body).start
            || on_another_axis(axis.across(anchor), axis.across(body), axis.include_sizes)
        {
            floor = axis.along(anchor).start / scale;
            if axis.include_sizes && self.compaction_has_fixed(view) {
                floor = floor.round();
            }
        }

        let ceil = axis.axis.coordinate(position) / scale;
        let mut next = floor - f64::from(floor_decrease);
        if !next.is_finite() || !ceil.is_finite() {
            return Err(Error::InvalidGraph);
        }
        let count = (ceil - next).floor() + 1.0;
        if count > MAX_CANDIDATE_COUNT as f64 {
            return Err(Error::WorkLimit);
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let mut candidates = Vec::with_capacity(count.max(0.0) as usize);
        while next <= ceil {
            work.step().map_err(WorkError::into_layout_error)?;
            candidates.push(axis.axis.with_coordinate(position, next * scale));
            let incremented = next + 1.0;
            if incremented == next {
                return Err(Error::WorkLimit);
            }
            next = incremented;
        }
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok(candidates)
    }

    pub(super) fn furthest_behind_compaction(
        &self,
        view: ViewId,
        geometry: AxisGeometry,
    ) -> Result<usize, Error> {
        let (&initial, rest) = self
            .view(view)
            .nodes
            .split_first()
            .ok_or(Error::InvalidGraph)?;
        let mut first = initial;
        let mut position = geometry.along(self.compaction_box(initial)?).start;
        for &node in rest {
            let current = geometry.along(self.compaction_box(node)?).start;
            if current < position {
                first = node;
                position = current;
            }
        }
        Ok(first)
    }
}

fn on_another_axis(anchor: Range, body: Range, include_sizes: bool) -> bool {
    if include_sizes {
        anchor.start > body.end() || anchor.end() < body.start
    } else {
        anchor.start != body.start
    }
}
