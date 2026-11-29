// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/balance_route_guard.go.

use super::{
    Error, Point, SEGMENT_SPACING_BUFFER, SourceRouteGuard, UNBOUNDED_SEGMENT_MOVE, go_max, go_min,
};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Range {
    pub(super) floor: f64,
    pub(super) ceil: f64,
}

impl Range {
    pub(super) const UNBOUNDED: Self = Self {
        floor: f64::NEG_INFINITY,
        ceil: f64::INFINITY,
    };

    pub(super) fn length(self) -> f64 {
        self.ceil - self.floor
    }

    pub(super) fn bounded_by(mut self, center: f64) -> Self {
        if self.floor == f64::NEG_INFINITY {
            self.floor = center - UNBOUNDED_SEGMENT_MOVE;
        }
        if self.ceil == f64::INFINITY {
            self.ceil = center + UNBOUNDED_SEGMENT_MOVE;
        }
        self
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct CachedBounds(Option<([Point; 2], Range)>);

impl CachedBounds {
    pub(super) fn update(
        &mut self,
        points: [Point; 2],
        locks: &[[Point; 2]],
        known: usize,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<Range, Error> {
        let prior = self.0.filter(|(prior, _)| *prior == points);
        let known = if prior.is_some() { known } else { 0 };
        let mut range = movement_range(points, &locks[known..], guard)?;
        if let Some((_, prior)) = prior.filter(|_| known != 0) {
            range.floor = go_max(range.floor, prior.floor);
            range.ceil = go_min(range.ceil, prior.ceil);
        }
        self.0 = Some((points, range));
        Ok(range)
    }
}

fn movement_range(
    [first, last]: [Point; 2],
    locked: &[[Point; 2]],
    guard: &mut SourceRouteGuard<'_>,
) -> Result<Range, Error> {
    let mut range = Range::UNBOUNDED;
    if first == last {
        guard.step()?;
        return Ok(range);
    }
    let coordinate = |point: Point| {
        if first.x == last.x {
            [point.x, point.y]
        } else {
            [point.y, point.x]
        }
    };
    let [position, start] = coordinate(first);
    let [_, end] = coordinate(last);
    for &[other_first, other_last] in locked {
        guard.step()?;
        let [other_position, other_start] = coordinate(other_first);
        let [_, other_end] = coordinate(other_last);
        if other_end < start - SEGMENT_SPACING_BUFFER || other_start > end + SEGMENT_SPACING_BUFFER
        {
            continue;
        }
        if other_position <= position {
            range.floor = go_max(range.floor, other_position);
        } else {
            range.ceil = go_min(range.ceil, other_position);
        }
    }
    Ok(range)
}
