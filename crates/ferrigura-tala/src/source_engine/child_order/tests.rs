// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/proximity/herding_test.go.

use std::cell::Cell;

use super::*;
use crate::limits::{CancelReason, WorkErrorKind};

#[test]
fn orders_isolated_children_before_local_abduction_paths() {
    let edges = [(2, 3), (3, 4), (4, 5)].map(|(from, to)| {
        Some(ChildAbduction {
            current_from: Some(from),
            current_to: Some(to),
        })
    });
    assert_eq!(
        place_children_order(
            &[Some(1), Some(2), Some(3), Some(4)],
            &edges,
            Cancellation::None
        ),
        Ok(vec![1, 2, 3, 4])
    );
}

#[test]
fn rejects_nil_or_duplicate_children_and_nil_abductions() {
    for (children, abductions, error) in [
        (vec![None], vec![], ChildOrderError::MissingChild),
        (
            vec![Some(1), Some(1)],
            vec![],
            ChildOrderError::DuplicateChild(1),
        ),
        (vec![Some(1)], vec![None], ChildOrderError::MissingAbduction),
    ] {
        assert_eq!(
            place_children_order(&children, &abductions, Cancellation::None),
            Err(error)
        );
    }
}

#[test]
fn preserves_preemptive_and_midscan_cancellation() {
    let want = Err(ChildOrderError::Cancelled(WorkError {
        location: "PlaceChildrenOrder",
        kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
    }));
    let preemptive = || Some(CancelReason::Cancelled);
    assert_eq!(
        place_children_order(&[Some(1)], &[], Cancellation::Signal(&preemptive)),
        want
    );

    let checks = Cell::new(0);
    let midscan = || {
        checks.set(checks.get() + 1);
        (checks.get() > 2).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        place_children_order(
            &[Some(1), Some(2), Some(3)],
            &[],
            Cancellation::Poll(&midscan)
        ),
        want
    );
    assert_eq!(checks.get(), 3);
}
