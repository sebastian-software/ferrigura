// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_edge_set.go.

use super::{Direction, Error, RouteScan, Segment, VertexIdentity, source_segments_intersect};
use crate::fast_hash::FastHashSet;

#[derive(Default)]
pub(super) struct RouteSegments {
    identities: FastHashSet<[VertexIdentity; 2]>,
    axes: [Vec<Line>; 2],
}

struct Line {
    coordinate: f64,
    segments: Vec<Segment>,
}

impl RouteSegments {
    pub(super) fn add(
        &mut self,
        identities: [VertexIdentity; 2],
        segment: Segment,
        work: &mut impl RouteScan,
    ) -> Result<bool, Error> {
        work.step()?;
        if self.identities.contains(&identities) {
            return Ok(false);
        }
        if let Some(direction) = segment.direction() {
            let (axis, start, _) = ordered(segment, direction);
            let lines = &mut self.axes[axis_index(direction)];
            let index = lines.partition_point(|line| line.coordinate < axis);
            let exists = lines.get(index).is_some_and(|line| line.coordinate == axis);
            if !exists {
                work.add(lines.len() + 1)?;
            }
            let count = if exists {
                lines[index].segments.len()
            } else {
                0
            };
            work.add(count + 1)?;
            if !exists {
                lines.insert(
                    index,
                    Line {
                        coordinate: axis,
                        segments: Vec::with_capacity(16),
                    },
                );
            }
            let values = &mut lines[index].segments;
            let insert = values.partition_point(|&other| ordered(other, direction).1 < start);
            values.insert(insert, segment);
        }
        self.identities.insert(identities);
        work.check()?;
        Ok(true)
    }

    pub(super) fn overlapping(
        &self,
        segment: Segment,
        work: &mut impl RouteScan,
    ) -> Result<Vec<Segment>, Error> {
        let mut found = Vec::new();
        let Some(direction) = segment.direction() else {
            return Ok(found);
        };
        let (axis, _, _) = ordered(segment, direction);
        for &other in self.line(direction, axis) {
            work.step()?;
            if source_segments_intersect(segment.from, segment.to, other.from, other.to) {
                found.push(other);
            }
        }
        Ok(found)
    }

    pub(super) fn intersects(
        &self,
        segment: Segment,
        work: &mut impl RouteScan,
    ) -> Result<bool, Error> {
        let direction = if segment.from.y == segment.to.y {
            Direction::Horizontal
        } else if segment.from.x == segment.to.x {
            Direction::Vertical
        } else {
            return Ok(false);
        };
        let (axis, min, max) = ordered(segment, direction);
        for &other in self.line(direction, axis) {
            work.step()?;
            let (_, start, end) = ordered(other, direction);
            if max <= start {
                break;
            }
            if end > min && !segment.shares_point(other) {
                return Ok(true);
            }
        }
        let perpendicular = if direction == Direction::Horizontal {
            Direction::Vertical
        } else {
            Direction::Horizontal
        };
        let lines = &self.axes[axis_index(perpendicular)];
        let begin = lines.partition_point(|line| line.coordinate < min);
        work.steps(begin)?;
        for line in &lines[begin..] {
            work.step()?;
            if max < line.coordinate {
                break;
            }
            for &other in &line.segments {
                work.step()?;
                let (_, start, end) = ordered(other, perpendicular);
                if axis < start {
                    break;
                }
                if axis <= end && !segment.shares_point(other) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn line(&self, direction: Direction, coordinate: f64) -> &[Segment] {
        let lines = &self.axes[axis_index(direction)];
        let index = lines.partition_point(|line| line.coordinate < coordinate);
        lines
            .get(index)
            .filter(|line| line.coordinate == coordinate)
            .map_or(&[], |line| line.segments.as_slice())
    }
}

fn axis_index(direction: Direction) -> usize {
    usize::from(direction == Direction::Vertical)
}

fn ordered(segment: Segment, direction: Direction) -> (f64, f64, f64) {
    let (axis, a, b) = match direction {
        Direction::Horizontal => (segment.from.y, segment.from.x, segment.to.x),
        Direction::Vertical => (segment.from.x, segment.from.y, segment.to.y),
    };
    (axis, a.min(b), a.max(b))
}

#[cfg(test)]
mod tests;
