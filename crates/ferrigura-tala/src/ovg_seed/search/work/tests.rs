use std::cell::Cell;

use crate::limits::CancelReason;

use super::*;

#[test]
fn route_search_checks_cancellation_before_overflowing_reservations() {
    let cancelled = Cell::new(false);
    let signal = || cancelled.get().then_some(CancelReason::Cancelled);
    let mut work = RouteSearchWork::new(u64::MAX, Cancellation::Signal(&signal)).unwrap();
    cancelled.set(true);
    assert_eq!(work.reserve_product(u64::MAX, 2), Err(Error::Cancelled));
    assert_eq!(work.reserve_sum(u64::MAX, 1), Err(Error::Cancelled));
    assert_eq!(work.used(), 0);
}

#[test]
fn route_search_rejects_unsigned_overflow_without_charging() {
    let mut work = RouteSearchWork::new(u64::MAX, Cancellation::None).unwrap();
    work.used = u64::MAX;
    assert_eq!(work.step(), Err(Error::WorkLimit));
    assert_eq!(work.used(), u64::MAX);

    work.used = 0;
    assert_eq!(work.reserve_product(u64::MAX, 2), Err(Error::WorkLimit));
    assert_eq!(work.reserve_sum(u64::MAX, 1), Err(Error::WorkLimit));
    assert_eq!(work.used(), 0);

    let signal = || None;
    let mut work = RouteSearchWork::new(u64::MAX, Cancellation::Signal(&signal)).unwrap();
    work.used = u64::MAX - 3;
    work.next_check = work.used;
    assert_eq!(work.step_many(10), Err(Error::WorkLimit));
    assert_eq!(work.used(), u64::MAX);
}

#[test]
fn route_search_bulk_steps_match_literal_steps() {
    let signal = || None;
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    for limit in [0, 1, 5, 1023, 1024, 1025, 3000] {
        for used in [0, 1, 4, 1022, 1023, 1024, 2047, 2999, 3000] {
            if used > limit {
                continue;
            }
            for next_check in [0, used, used + 1, used + 1024, 1024, 2048] {
                for units in [0, 1, 2, 3, 1023, 1024, 1025, 4000] {
                    let cancellation = Cancellation::Signal(&signal);
                    let mut literal = RouteSearchWork {
                        used,
                        limit,
                        next_check,
                        cancellation,
                    };
                    let mut bulk = RouteSearchWork { ..literal };
                    let expected = (0..units).try_for_each(|_| literal.step());
                    assert_eq!(bulk.step_many(units), expected);
                    assert_eq!(
                        (bulk.used, bulk.next_check),
                        (literal.used, literal.next_check)
                    );
                    for value in [bulk.used, bulk.next_check, u64::from(expected.is_err())] {
                        digest = (digest ^ value).wrapping_mul(0x0100_0000_01b3);
                    }
                }
            }
        }
    }
    assert_eq!(digest, 0x42e7_5577_e73a_c520);
    if let Ok(expected) = std::env::var("TALA_TEST_SEARCH_WORK_DIGEST") {
        assert_eq!(format!("{digest:016x}"), expected);
    }
}

#[test]
fn route_search_signal_and_error_poll_stop_before_the_rejected_step() {
    for (kind, expected) in [("signal", 2048), ("poll", 1)] {
        let polls = Cell::new(0);
        let check = || {
            polls.set(polls.get() + 1);
            (polls.get() == 3).then_some(CancelReason::Cancelled)
        };
        let cancellation = if kind == "signal" {
            Cancellation::Signal(&check)
        } else {
            Cancellation::Poll(&check)
        };
        let mut work = RouteSearchWork::new(3000, cancellation).unwrap();
        assert_eq!(work.step_many(3000), Err(Error::Cancelled), "{kind}");
        assert_eq!(work.used(), expected, "{kind}");
    }
}
