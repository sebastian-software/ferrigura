// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/segment_crossing.go.

use crate::Point;
use crate::context::{Cancellation, Cancelled};
use crate::limits::WorkError;

const SEGMENT_POLL_INTERVAL: usize = 64;

/// Counts oriented segment crossings, excluding equal starts and equal ends.
///
/// # Errors
/// Returns a cancellation error for the whole evaluation. No partial count
/// is published on cancellation.
pub fn count_segment_crossings(
    segments: &[[Point; 2]],
    cancellation: Cancellation<'_>,
) -> Result<i64, WorkError> {
    count_segment_crossings_context(segments, cancellation).map_err(WorkError::from_cancellation)
}

pub(crate) fn count_segment_crossings_context(
    segments: &[[Point; 2]],
    cancellation: Cancellation<'_>,
) -> Result<i64, Cancelled> {
    let check = || {
        if let Some(reason) = cancellation.reason() {
            return Err(Cancelled {
                location: "EdgeLength",
                reason,
            });
        }
        Ok(())
    };
    check()?;
    let check_at = |index: usize| {
        if index.is_multiple_of(SEGMENT_POLL_INTERVAL) {
            check()?;
        }
        Ok(())
    };
    let mut count = 0;
    for (index, &[start, end]) in segments
        .iter()
        .take(segments.len().saturating_sub(1))
        .enumerate()
    {
        check_at(index)?;
        let [[left, right], [top, bottom]] = ordered_bounds(start, end);
        for (offset, &[next_start, next_end]) in segments[index + 1..].iter().enumerate() {
            check_at(offset)?;
            if outside_axis(next_start.x, next_end.x, left, right)
                || outside_axis(next_start.y, next_end.y, top, bottom)
                || start == next_start
                || end == next_end
            {
                continue;
            }
            count += i64::from(segments_cross(start, end, next_start, next_end));
        }
    }
    check()?;
    Ok(count)
}

fn ordered_bounds(start: Point, end: Point) -> [[f64; 2]; 2] {
    fn axis(start: f64, end: f64) -> [f64; 2] {
        if end < start {
            [end, start]
        } else {
            [start, end]
        }
    }
    [axis(start.x, end.x), axis(start.y, end.y)]
}

fn outside_axis(start: f64, end: f64, min: f64, max: f64) -> bool {
    if start < end {
        end < min || max < start
    } else {
        start < min || max < end
    }
}

/// Intersections of nonparallel segments include endpoint contact.
pub(crate) fn segments_cross(u0: Point, u1: Point, v0: Point, v1: Point) -> bool {
    let denominator = (u1.y - u0.y) * (v1.x - v0.x) - (u1.x - u0.x) * (v1.y - v0.y);
    if denominator == 0.0 {
        return false;
    }
    let s = ((v1.x - v0.x) * (v0.y - u0.y) - (v1.y - v0.y) * (v0.x - u0.x)) / denominator;
    // Go's ordered rejection leaves a NaN s to the subsequent t check.
    #[allow(clippy::manual_range_contains)]
    if s < 0.0 || s > 1.0 {
        return false;
    }
    let t = ((u1.x - u0.x) * (v0.y - u0.y) - (u1.y - u0.y) * (v0.x - u0.x)) / denominator;
    (0.0..=1.0).contains(&t)
}

#[cfg(test)]
mod tests;
