// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimization_guard.go.

use std::cmp::Ordering;
use std::fmt;

use crate::limits::{OptimizationError, OptimizationErrorKind, OptimizationWorkGuard};
use crate::{Error, NodeGeometry, Point};

const MAX_TOPOLOGY_REFERENCES: usize = 1_000_000;
const INSERTION_SORT_LIMIT: usize = 12;

#[derive(Clone, Copy)]
pub(super) struct Neighbor {
    pub(super) id: i64,
    pub(super) origin: Point,
    pub(super) size: Point,
}

impl Neighbor {
    pub(super) fn positioned(id: i64, node: &NodeGeometry) -> Self {
        Self {
            id,
            origin: Point {
                x: node.x,
                y: node.y,
            },
            size: Point {
                x: node.width,
                y: node.height,
            },
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Sizeless,
    Sized(f64),
}

#[derive(Debug, PartialEq, Eq)]
enum InvalidInput {
    Empty,
    ReferenceLimit,
    Unpositioned,
    Cell,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct MedianError {
    location: &'static str,
    cause: MedianFailure,
}

#[derive(Debug, PartialEq, Eq)]
enum MedianFailure {
    Work(OptimizationError),
    Invalid(InvalidInput),
}

impl fmt::Display for MedianError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.cause {
            MedianFailure::Work(error) => fmt::Display::fmt(&error, f),
            MedianFailure::Invalid(ref input) => {
                let reason = match input {
                    InvalidInput::Empty => "cannot compute a median without positioned neighbors",
                    InvalidInput::ReferenceLimit => {
                        return write!(
                            f,
                            "TALA {} median inputs exceed limit {MAX_TOPOLOGY_REFERENCES}",
                            self.location
                        );
                    }
                    InvalidInput::Unpositioned => {
                        "cannot compute a median with an unpositioned neighbor"
                    }
                    InvalidInput::Cell => "requires a finite positive cell size",
                };
                write!(f, "TALA {} {reason}", self.location)
            }
        }
    }
}

impl From<OptimizationError> for MedianError {
    fn from(error: OptimizationError) -> Self {
        Self {
            location: error.location,
            cause: MedianFailure::Work(error),
        }
    }
}

impl MedianError {
    pub(super) fn into_layout_error(self) -> Error {
        match self.cause {
            MedianFailure::Work(OptimizationError {
                kind: OptimizationErrorKind::Cancelled(_),
                ..
            }) => Error::Cancelled,
            MedianFailure::Work(_) | MedianFailure::Invalid(InvalidInput::ReferenceLimit) => {
                Error::WorkLimit
            }
            MedianFailure::Invalid(_) => Error::InvalidGraph,
        }
    }
}

pub(super) fn median(
    neighbors: impl ExactSizeIterator<Item = Option<Neighbor>>,
    mode: Mode,
    guard: &mut OptimizationWorkGuard<'_>,
) -> Result<Point, MedianError> {
    let length = neighbors.len();
    let location = guard.location();
    let invalid = |input| MedianError {
        location,
        cause: MedianFailure::Invalid(input),
    };
    if length == 0 {
        return Err(invalid(InvalidInput::Empty));
    }
    if length > MAX_TOPOLOGY_REFERENCES {
        return Err(invalid(InvalidInput::ReferenceLimit));
    }
    let mut small = [Neighbor {
        id: 0,
        origin: Point { x: 0.0, y: 0.0 },
        size: Point { x: 0.0, y: 0.0 },
    }; INSERTION_SORT_LIMIT];
    let mut large;
    let prepared = if length <= small.len() {
        let slots = &mut small[..length];
        for (slot, node) in slots.iter_mut().zip(neighbors) {
            guard.step()?;
            *slot = node.ok_or_else(|| invalid(InvalidInput::Unpositioned))?;
        }
        slots
    } else {
        large = Vec::with_capacity(length);
        for node in neighbors {
            guard.step()?;
            large.push(node.ok_or_else(|| invalid(InvalidInput::Unpositioned))?);
        }
        large.as_mut_slice()
    };
    let charged_length = i64::try_from(length).expect("median bounds checked");
    let mut axis = |coordinate: fn(Point) -> f64| -> Result<f64, MedianError> {
        guard.add_sort(charged_length)?;
        Ok(axis_median(prepared, coordinate, mode))
    };
    let mut x = axis(|point| point.x)?;
    let mut y = axis(|point| point.y)?;
    if let Mode::Sized(cell) = mode {
        if !cell.is_finite() || cell <= 0.0 {
            return Err(invalid(InvalidInput::Cell));
        }
        x /= cell;
        y /= cell;
    }
    Ok(Point { x, y })
}

fn axis_median(neighbors: &[Neighbor], coordinate: fn(Point) -> f64, mode: Mode) -> f64 {
    let start = |node: Neighbor| coordinate(node.origin);
    let half = |node: Neighbor| coordinate(node.size) / 2.0;
    let key = |node: Neighbor| match mode {
        Mode::Sizeless => start(node),
        Mode::Sized(_) => start(node) + half(node),
    };
    let less = |a: Neighbor, b: Neighbor| {
        let (x, y) = (key(a), key(b));
        if x == y { a.id < b.id } else { x < y }
    };
    let middle = neighbors.len() / 2;
    let (high, low) = if neighbors.len() <= INSERTION_SORT_LIMIT {
        // Go's sort.Slice uses insertion sort for these lengths. Its less
        // function leaves NaN keys and identical IDs in their observed order.
        let mut order = [0; INSERTION_SORT_LIMIT];
        for i in 1..neighbors.len() {
            order[i] = i;
            let mut slot = i;
            while slot > 0 && less(neighbors[order[slot]], neighbors[order[slot - 1]]) {
                order.swap(slot, slot - 1);
                slot -= 1;
            }
        }
        (
            neighbors[order[middle]],
            neighbors[order[middle.saturating_sub(1)]],
        )
    } else {
        // Measured production bodies have finite coordinates and unique
        // entity identities. Equal keys with an equal identity repeat a body.
        let mut order = (0..neighbors.len()).collect::<Vec<_>>();
        order.sort_unstable_by(|&first, &second| {
            let (a, b) = (neighbors[first], neighbors[second]);
            let (x, y) = (key(a), key(b));
            if x == y {
                a.id.cmp(&b.id)
            } else {
                x.partial_cmp(&y)
                    .unwrap_or_else(|| match (x.is_nan(), y.is_nan()) {
                        (true, true) => a.id.cmp(&b.id),
                        (true, false) => Ordering::Greater,
                        _ => Ordering::Less,
                    })
            }
        });
        (neighbors[order[middle]], neighbors[order[middle - 1]])
    };
    match (mode, neighbors.len().is_multiple_of(2)) {
        (Mode::Sizeless, true) => (start(high) + 0.5 + start(low)) / 2.0,
        (Mode::Sizeless, false) => start(high) + 0.5,
        (Mode::Sized(_), true) => (key(high) + start(low) + half(low)) / 2.0,
        (Mode::Sized(_), false) => key(high),
    }
}

#[cfg(test)]
mod tests;
