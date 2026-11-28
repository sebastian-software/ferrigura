use std::cell::Cell;

use super::*;
use crate::limits::{CancelReason, WorkErrorKind};

const fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

#[test]
fn segment_crossing_counts_end_to_start_contact_but_excludes_equal_starts_and_ends() {
    let diagonal = [point(0.0, 0.0), point(2.0, 2.0)];
    let cases = [
        ([diagonal, [point(0.0, 2.0), point(2.0, 0.0)]], 1),
        ([diagonal, [point(0.0, 0.0), point(2.0, 0.0)]], 0),
        ([diagonal, [point(0.0, 2.0), point(2.0, 2.0)]], 0),
        ([diagonal, [point(2.0, 2.0), point(4.0, 0.0)]], 1),
        (
            [
                [point(0.0, 0.0), point(2.0, 0.0)],
                [point(1.0, 0.0), point(3.0, 0.0)],
            ],
            0,
        ),
    ];
    for (segments, expected) in cases {
        assert_eq!(
            count_segment_crossings(&segments, Cancellation::None),
            Ok(expected)
        );
    }
}

#[test]
fn crossing_count_cancellation_reports_edge_length_without_a_partial_result() {
    let cancellation = Cancellation::Signal(&|| Some(CancelReason::Cancelled));
    let segments = [
        [point(0.0, 0.0), point(2.0, 2.0)],
        [point(0.0, 2.0), point(2.0, 0.0)],
    ];
    let result = count_segment_crossings(&segments, cancellation);
    assert_eq!(result.unwrap_or(0), 0);
    let error = result.unwrap_err();
    assert_eq!(
        error.kind,
        WorkErrorKind::Cancelled(CancelReason::Cancelled)
    );
    assert_eq!(error.to_string(), "EdgeLength: context canceled");
}

#[test]
fn segment_crossing_checks_match_the_pinned_go_boundaries() {
    let segments: Vec<_> = (0..129)
        .map(|index| {
            [
                point(0.0, f64::from(index)),
                point(10.0, f64::from(128 - index)),
            ]
        })
        .collect();
    for (cancel_at, expected_polls, expected_count) in [
        (0, 196, Some(8_256)),
        (1, 1, None),
        (3, 3, None),
        (195, 195, None),
        (196, 196, None),
        (197, 196, Some(8_256)),
    ] {
        let polls = Cell::new(0);
        let poll = || {
            polls.set(polls.get() + 1);
            (cancel_at != 0 && polls.get() >= cancel_at).then_some(CancelReason::Cancelled)
        };
        let count = count_segment_crossings(&segments, Cancellation::Poll(&poll));
        assert_eq!(polls.get(), expected_polls, "cancel at poll {cancel_at}");
        assert_eq!(count.ok(), expected_count, "cancel at poll {cancel_at}");
    }
}
