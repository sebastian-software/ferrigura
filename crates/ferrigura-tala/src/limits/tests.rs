use std::cell::Cell;

use super::*;
use crate::go_rand::GoRand;

const CANCELED: WorkErrorKind = WorkErrorKind::Cancelled(CancelReason::Cancelled);

fn cancel_cases(mut run: impl FnMut(Cancellation<'_>, &Cell<bool>, i64)) {
    let canceled = Cell::new(false);
    let signal = || canceled.get().then_some(CancelReason::Cancelled);
    run(Cancellation::Signal(&signal), &canceled, SIGNAL_POLL_STRIDE);

    canceled.set(false);
    let poll = || canceled.get().then_some(CancelReason::Cancelled);
    run(Cancellation::Poll(&poll), &canceled, ERROR_POLL_STRIDE);
}

#[test]
fn work_guard_preserves_limit_and_cancellation_errors() {
    let mut guard = WorkGuard::new(Cancellation::None, "test", 2).unwrap();
    assert_eq!(guard.step(), Ok(()));
    assert_eq!(guard.step(), Ok(()));
    let limit = guard.step().unwrap_err();
    assert_eq!(limit.kind, WorkErrorKind::Limit(2));
    assert_eq!(limit.to_string(), "TALA test work exceeds limit 2");

    let Err(canceled) = WorkGuard::new(
        Cancellation::Signal(&|| Some(CancelReason::Cancelled)),
        "canceled test",
        2,
    ) else {
        panic!("canceled setup succeeded");
    };
    assert_eq!(canceled.kind, CANCELED);
    assert_eq!(canceled.to_string(), "canceled test: context canceled");
}

#[test]
fn work_guard_rejects_negative_and_exceeded_zero_limits() {
    let Err(negative) = WorkGuard::new(Cancellation::None, "negative test", -1) else {
        panic!("negative limit was accepted");
    };
    assert_eq!(negative.kind, WorkErrorKind::NegativeLimit);
    assert_eq!(
        negative.to_string(),
        "TALA negative test work limit must not be negative"
    );

    let mut guard = WorkGuard::new(Cancellation::None, "zero test", 0).unwrap();
    let exceeded = guard.step().unwrap_err();
    assert_eq!(exceeded.kind, WorkErrorKind::Limit(0));
    assert_eq!(exceeded.to_string(), "TALA zero test work exceeds limit 0");
}

#[test]
fn work_guard_add_observes_crossed_cancellation_stride() {
    cancel_cases(|cancellation, canceled, stride| {
        for limit in [stride + 1, stride] {
            canceled.set(false);
            let mut guard = WorkGuard::new(cancellation, "crossed stride", limit).unwrap();
            guard.step().unwrap();
            canceled.set(true);

            let error = guard.add(stride).unwrap_err();
            assert_eq!(error.kind, CANCELED);
            assert_eq!(error.to_string(), "crossed stride: context canceled");
            assert_eq!(guard.used(), stride + 1);
        }
    });
}

#[test]
fn work_guard_add_limit_precedes_cancellation_without_accepted_boundary() {
    cancel_cases(|cancellation, canceled, stride| {
        for (initial, added, initial_over_limit) in [
            (1, stride - 1, false),
            (stride - 1, 1, false),
            (stride, 0, true),
            (1, i64::MAX, false),
        ] {
            canceled.set(false);
            let mut guard = WorkGuard::new(cancellation, "overflow ordering", stride - 1).unwrap();
            assert_eq!(guard.add(initial).is_err(), initial_over_limit);
            canceled.set(true);

            let error = guard.add(added).unwrap_err();
            assert_eq!(error.kind, WorkErrorKind::Limit(stride - 1));
            assert_eq!(
                error.to_string(),
                format!("TALA overflow ordering work exceeds limit {}", stride - 1)
            );
            assert_eq!(guard.used(), stride);
        }
    });
}

#[test]
fn work_guard_zero_charge_preserves_boundary_polling() {
    for (steps, expected) in [(0, Err(CANCELED)), (1, Ok(()))] {
        let canceled = Cell::new(false);
        let signal = || canceled.get().then_some(CancelReason::Cancelled);
        let mut guard =
            WorkGuard::new(Cancellation::Signal(&signal), "zero charge", 10_000).unwrap();
        for _ in 0..steps {
            guard.step().unwrap();
        }
        canceled.set(true);
        assert_eq!(guard.add(0).map_err(|error| error.kind), expected);
        assert_eq!(guard.used(), steps);
    }
}

#[test]
fn check_observes_deadlines_outside_the_charged_polling_boundary() {
    let expired = Cell::new(false);
    let reason = || expired.get().then_some(CancelReason::DeadlineExceeded);
    for cancellation in [Cancellation::Signal(&reason), Cancellation::Poll(&reason)] {
        expired.set(false);
        let mut guard = WorkGuard::new(cancellation, "deadline", 200).unwrap();
        guard.set_limit(100);
        expired.set(true);
        assert_eq!(guard.step(), Ok(()));
        let error = guard.finish().unwrap_err();
        assert_eq!(
            error.kind,
            WorkErrorKind::Cancelled(CancelReason::DeadlineExceeded)
        );
        assert_eq!(error.to_string(), "deadline: context deadline exceeded");
        assert_eq!(guard.used(), 1);
    }
}

// The reference below keeps the original Step and Add division-based checks
// from the pinned Go fast-path test.
struct Reference<'a> {
    used: i64,
    limit: i64,
    stride: i64,
    poll: &'a dyn Fn() -> bool,
}

impl Reference<'_> {
    fn step(&mut self) -> Result<(), WorkErrorKind> {
        self.used = self.used.wrapping_add(1);
        if self.used > self.limit {
            return Err(WorkErrorKind::Limit(self.limit));
        }
        if self.used % self.stride == 0 {
            self.check()?;
        }
        Ok(())
    }

    fn add(&mut self, units: i64) -> Result<(), WorkErrorKind> {
        let previous = self.used;
        if units > self.limit || previous > self.limit - units {
            self.used = self.limit.wrapping_add(1);
            if previous <= self.limit && previous / self.stride != self.limit / self.stride {
                self.check()?;
            }
            return Err(WorkErrorKind::Limit(self.limit));
        }
        self.used = self.used.wrapping_add(units);
        if self.used % self.stride == 0 || previous / self.stride != self.used / self.stride {
            self.check()?;
        }
        Ok(())
    }

    fn check(&self) -> Result<(), WorkErrorKind> {
        if (self.poll)() { Err(CANCELED) } else { Ok(()) }
    }
}

#[test]
fn work_guard_fast_path_matches_reference() {
    let mut random = GoRand::new(7);
    let limits = [0, 1, 63, 64, 65, 1023, 1024, 1025, 5000, i64::MAX];
    for trial in 0..400 {
        let limit = limits[trial % limits.len()];
        let with_signal = trial % 2 == 1;
        let cancel_at = if with_signal {
            None
        } else {
            Some(2 + random.int31n(200))
        };
        let canceled = Cell::new(false);
        let actual_polls = Cell::new(0);
        let reference_polls = Cell::new(0);
        let reference_poll = || {
            if let Some(cancel_at) = cancel_at {
                reference_polls.set(reference_polls.get() + 1);
                reference_polls.get() >= cancel_at
            } else {
                canceled.get()
            }
        };
        let signal = || canceled.get().then_some(CancelReason::Cancelled);
        let poll_error = || {
            actual_polls.set(actual_polls.get() + 1);
            cancel_at
                .filter(|&cancel_at| actual_polls.get() >= cancel_at)
                .map(|_| CancelReason::Cancelled)
        };
        let (cancellation, stride) = if with_signal {
            (Cancellation::Signal(&signal), SIGNAL_POLL_STRIDE)
        } else {
            (Cancellation::Poll(&poll_error), ERROR_POLL_STRIDE)
        };
        let mut actual = WorkGuard::new(cancellation, "fast", limit).unwrap();
        let mut reference = Reference {
            used: 0,
            limit,
            stride,
            poll: &reference_poll,
        };
        assert_eq!(reference.check(), Ok(()));
        let cancel_op = random.int31n(6000);
        for op in 0..6000 {
            if op == cancel_op {
                canceled.set(true);
            }
            let (got, expected) = match random.int31n(100) {
                0..90 => (actual.step(), reference.step()),
                choice => {
                    let upper = if choice < 95 { 130 } else { 3000 };
                    let units = i64::try_from(random.int31n(upper)).unwrap();
                    (actual.add(units), reference.add(units))
                }
            };
            assert_eq!(
                got.map_err(|error| error.kind),
                expected,
                "trial {trial}, op {op}"
            );
            if let Err(error) = got {
                let expected_message = match expected.unwrap_err() {
                    WorkErrorKind::Limit(limit) => format!("TALA fast work exceeds limit {limit}"),
                    _ => "fast: context canceled".to_owned(),
                };
                assert_eq!(error.to_string(), expected_message);
            }
            assert_eq!(actual.used(), reference.used, "trial {trial}, op {op}");
            assert_eq!(
                actual_polls.get(),
                reference_polls.get(),
                "trial {trial}, op {op}"
            );
        }
    }
}
