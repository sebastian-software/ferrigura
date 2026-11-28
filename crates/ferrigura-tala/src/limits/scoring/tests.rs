// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/poll_test.go.

use std::cell::Cell;

use super::{SCORING_POLL_INTERVAL, ScoringPoll, poll_slice};
use crate::limits::{CancelReason, Cancellation, WorkError, WorkErrorKind};

#[test]
fn score_poll_observes_every_entry_loop_check_and_slice_point_without_signal() {
    let polls = Cell::new(0);
    let observe = || {
        polls.set(polls.get() + 1);
        None
    };
    let poll = ScoringPoll::new(Cancellation::Poll(&observe)).unwrap();
    for index in 0..200 {
        poll.at(index).unwrap();
        poll.check().unwrap();
    }
    poll_slice(129, || poll.check()).unwrap();
    assert_eq!(polls.get(), 1 + 4 + 200 + 3);
    assert_eq!(poll.checkpoints.get(), polls.get());
}

#[test]
fn score_poll_samples_a_late_signal_within_one_stride_and_on_entry() {
    let cancelled = Cell::new(false);
    let signal = || cancelled.get().then_some(CancelReason::Cancelled);
    let cancellation = Cancellation::Signal(&signal);
    let poll = ScoringPoll::new(cancellation).unwrap();
    for _ in 0..10 {
        poll.check().unwrap();
    }
    cancelled.set(true);
    let expected = WorkError {
        location: "EdgeLength",
        kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
    };
    let observed = (1..=SCORING_POLL_INTERVAL).find_map(|_| poll.check().err());
    assert_eq!(observed, Some(expected));
    assert_eq!(ScoringPoll::deferred(cancellation).entry(), Err(expected));
}
