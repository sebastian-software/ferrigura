// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimization_guard.go.

use crate::limits::{OptimizationError, OptimizationWorkGuard};
use crate::{Error, Point};

#[derive(Debug, PartialEq)]
pub(super) enum MedianError {
    Work(OptimizationError),
    UnpositionedNeighbor,
    InvalidCellSize,
}

impl From<OptimizationError> for MedianError {
    fn from(error: OptimizationError) -> Self {
        Self::Work(error)
    }
}

impl MedianError {
    pub(super) fn into_layout_error(self) -> Error {
        match self {
            MedianError::Work(error) => error.into_layout_error(),
            MedianError::UnpositionedNeighbor | MedianError::InvalidCellSize => Error::InvalidGraph,
        }
    }
}

pub(super) struct SizedNeighbor {
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) cell: f64,
}

/// The source singleton median keeps both sort barriers even though their
/// comparison count is zero. Position validation occurs before either poll.
pub(super) fn optimizer_singleton_median(
    position: Option<Point>,
    measured: Option<SizedNeighbor>,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<Point, MedianError> {
    work.step()?;
    let position = position.ok_or(MedianError::UnpositionedNeighbor)?;
    work.add_sort(1)?;
    work.add_sort(1)?;
    if let Some(SizedNeighbor {
        width,
        height,
        cell,
    }) = measured
    {
        if cell <= 0.0 || !cell.is_finite() {
            return Err(MedianError::InvalidCellSize);
        }
        Ok(Point {
            x: (position.x + width / 2.0) / cell,
            y: (position.y + height / 2.0) / cell,
        })
    } else {
        Ok(Point {
            x: position.x + 0.5,
            y: position.y + 0.5,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::{CancelReason, Cancellation, OptimizationErrorKind};
    use std::cell::Cell;

    fn measured(cell: f64) -> Option<SizedNeighbor> {
        Some(SizedNeighbor {
            width: 4.0,
            height: 8.0,
            cell,
        })
    }

    #[test]
    fn optimizer_median_singleton() {
        let origin = Point { x: 1.25, y: -2.75 };
        for (dimensions, expected) in [
            (None, Point { x: 1.75, y: -2.25 }),
            (
                measured(3.0),
                Point {
                    x: 3.25 / 3.0,
                    y: 1.25 / 3.0,
                },
            ),
        ] {
            let polls = Cell::new(0);
            let poll = || {
                polls.set(polls.get() + 1);
                None
            };
            let mut work =
                OptimizationWorkGuard::new(Cancellation::Poll(&poll), "test", 1).unwrap();
            let actual = optimizer_singleton_median(Some(origin), dimensions, &mut work).unwrap();
            assert_eq!(actual.x.to_bits(), expected.x.to_bits());
            assert_eq!(actual.y.to_bits(), expected.y.to_bits());
            assert_eq!(work.used(), 1);
            assert_eq!(polls.get(), 3);
        }
        let polls = Cell::new(0);
        let poll = || {
            polls.set(polls.get() + 1);
            None
        };
        let mut work = OptimizationWorkGuard::new(Cancellation::Poll(&poll), "test", 1).unwrap();
        let nan = Point {
            x: f64::NAN,
            y: origin.y,
        };
        let actual = optimizer_singleton_median(Some(nan), None, &mut work).unwrap();
        assert!(actual.x.is_nan());
        assert_eq!(actual.y.to_bits(), (-2.25_f64).to_bits());
        assert_eq!(work.used(), 1);
        assert_eq!(polls.get(), 3);

        polls.set(0);
        let mut work = OptimizationWorkGuard::new(Cancellation::Poll(&poll), "test", 1).unwrap();
        work.step().unwrap();
        assert_eq!(
            optimizer_singleton_median(Some(nan), None, &mut work),
            Err(MedianError::Work(OptimizationError {
                location: "test",
                kind: OptimizationErrorKind::Limit(1),
            })),
        );
        assert_eq!(work.used(), 1);
        assert_eq!(polls.get(), 1);
    }

    #[test]
    fn optimizer_median_singleton_retains_error_order() {
        let position = Some(Point { x: 10.0, y: 15.0 });
        for (origin, dimensions, cancel_at, polls_expected, expected) in [
            (
                position,
                measured(0.0),
                3,
                3,
                MedianError::Work(OptimizationError {
                    location: "test",
                    kind: OptimizationErrorKind::Cancelled(CancelReason::Cancelled),
                }),
            ),
            (None, None, 2, 1, MedianError::UnpositionedNeighbor),
        ] {
            let polls = Cell::new(0);
            let cancel = || {
                polls.set(polls.get() + 1);
                (polls.get() >= cancel_at).then_some(CancelReason::Cancelled)
            };
            let mut work =
                OptimizationWorkGuard::new(Cancellation::Poll(&cancel), "test", 1).unwrap();
            assert_eq!(
                optimizer_singleton_median(origin, dimensions, &mut work),
                Err(expected)
            );
            assert_eq!(work.used(), 1);
            assert_eq!(polls.get(), polls_expected);
        }
    }
}
