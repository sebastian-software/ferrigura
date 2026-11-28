use std::cell::Cell;
use std::hint::black_box;

use super::*;
use crate::go_rand::GoRand;

#[derive(Default)]
struct CountingContext {
    calls: Cell<usize>,
    cancel_at: Cell<Option<usize>>,
}

impl CountingContext {
    fn prepare(&self, cancel_at: Option<usize>) {
        self.calls.set(0);
        self.cancel_at.set(cancel_at);
    }

    fn poll(&self) -> Option<CancelReason> {
        self.calls.set(self.calls.get() + 1);
        self.cancel_at
            .get()
            .filter(|&cancel_at| self.calls.get() >= cancel_at)
            .map(|_| CancelReason::Cancelled)
    }

    fn signal(&self) -> Option<CancelReason> {
        (self.cancel_at.get() == Some(1)).then_some(CancelReason::Cancelled)
    }
}

#[derive(Debug, Eq, PartialEq)]
struct Trace<Used> {
    setup_error: Option<String>,
    steps: Vec<Option<String>>,
    used: Used,
}

fn signed_trace(guard: Result<&mut WorkGuard<'_>, WorkError>, charges: &[i64]) -> Trace<i64> {
    let guard = match guard {
        Ok(guard) => guard,
        Err(error) => {
            return Trace {
                setup_error: Some(error.to_string()),
                steps: Vec::new(),
                used: 0,
            };
        }
    };
    let steps = charges
        .iter()
        .map(|&amount| {
            let result = if amount < 0 {
                guard.step()
            } else {
                guard.add(amount)
            };
            result.err().map(|error| error.to_string())
        })
        .collect();
    Trace {
        setup_error: None,
        steps,
        used: guard.used(),
    }
}

fn optimization_trace(
    guard: Result<&mut OptimizationWorkGuard<'_>, OptimizationError>,
    charges: &[i64],
) -> Trace<u64> {
    let guard = match guard {
        Ok(guard) => guard,
        Err(error) => {
            return Trace {
                setup_error: Some(error.to_string()),
                steps: Vec::new(),
                used: 0,
            };
        }
    };
    let steps = charges
        .iter()
        .map(|&amount| {
            let result = if amount < 0 {
                guard.step()
            } else {
                guard.add(amount.unsigned_abs())
            };
            result.err().map(|error| error.to_string())
        })
        .collect();
    Trace {
        setup_error: None,
        steps,
        used: guard.used(),
    }
}

#[test]
fn reused_and_acquired_work_guards_match_fresh_work_guards() {
    let mut random = GoRand::new(11);
    let contexts = [CountingContext::default(), CountingContext::default()];
    let signal_callbacks: [&dyn Fn() -> Option<CancelReason>; 2] =
        [&|| contexts[0].signal(), &|| contexts[1].signal()];
    let poll_callbacks: [&dyn Fn() -> Option<CancelReason>; 2] =
        [&|| contexts[0].poll(), &|| contexts[1].poll()];
    let mut reused_signed = WorkGuard::new(Cancellation::None, "previous", 0).unwrap();
    let mut reused_optimization =
        OptimizationWorkGuard::new(Cancellation::None, "previous", 0).unwrap();

    for trial in 0..2000 {
        let mut limit = i64::try_from(random.int31n(5000)).unwrap();
        if random.int31n(20) == 0 {
            limit = -1;
        }
        let cancel_at = (random.int31n(3) == 0).then(|| 1 + random.int31n(40));
        let with_signal = random.int31n(2) == 0;
        let operations: Vec<_> = (0..=random.int31n(200))
            .map(|_| match random.int31n(4) {
                0 => -1,
                1 => i64::try_from(random.int31n(3000)).unwrap(),
                _ => i64::try_from(random.int31n(40)).unwrap(),
            })
            .collect();

        // Alternate context storage so dirtying a previously used guard can
        // still poll its former context, as it can in the Go test.
        let slot = trial % contexts.len();
        let context = &contexts[slot];
        let cancellation = if with_signal {
            Cancellation::Signal(signal_callbacks[slot])
        } else {
            Cancellation::Poll(poll_callbacks[slot])
        };
        let optimization_limit = limit.max(0).unsigned_abs();

        context.prepare(cancel_at);
        let mut fresh_signed = WorkGuard::new(cancellation, "Reuse", limit);
        let expected_signed = signed_trace(fresh_signed.as_mut().map_err(|e| *e), &operations);
        let mut fresh_optimization =
            OptimizationWorkGuard::new(cancellation, "ReuseOpt", optimization_limit);
        let expected_optimization =
            optimization_trace(fresh_optimization.as_mut().map_err(|e| *e), &operations);
        let expected_polls = context.calls.get();

        context.prepare(cancel_at);
        let _ = reused_signed.add(17);
        let signed = reused_signed
            .reset(Some(cancellation), "Reuse", limit)
            .map(|()| &mut reused_signed);
        let actual_signed = signed_trace(signed, &operations);
        let _ = reused_optimization.add(5);
        let optimization = reused_optimization
            .reset(Some(cancellation), "ReuseOpt", optimization_limit)
            .map(|()| &mut reused_optimization);
        assert_eq!(
            actual_signed, expected_signed,
            "reused signed, trial {trial}"
        );
        assert_eq!(
            optimization_trace(optimization, &operations),
            expected_optimization,
            "reused optimization, trial {trial}"
        );
        assert_eq!(
            context.calls.get(),
            expected_polls,
            "reused polls, trial {trial}"
        );

        context.prepare(cancel_at);
        let mut signed = WorkGuard::acquire(Some(cancellation), "Reuse", limit);
        let actual_signed = signed_trace(signed.as_mut().map_err(|e| *e), &operations);
        let mut optimization =
            OptimizationWorkGuard::acquire(Some(cancellation), "ReuseOpt", optimization_limit);
        assert_eq!(
            actual_signed, expected_signed,
            "acquired signed, trial {trial}"
        );
        assert_eq!(
            optimization_trace(optimization.as_mut().map_err(|e| *e), &operations),
            expected_optimization,
            "acquired optimization, trial {trial}"
        );
        assert_eq!(
            context.calls.get(),
            expected_polls,
            "acquired polls, trial {trial}"
        );
    }

    let error = reused_signed.reset(None, "Nil", 1).unwrap_err();
    assert_eq!(error.kind, WorkErrorKind::MissingContext);
    assert_eq!(error.to_string(), "TALA Nil requires a context");
    let Err(error) = WorkGuard::acquire(None, "Nil", 1) else {
        panic!("acquisition without a context succeeded");
    };
    assert_eq!(error.kind, WorkErrorKind::MissingContext);
    assert_eq!(error.to_string(), "TALA Nil requires a context");
    let error = reused_optimization.reset(None, "Nil", 1).unwrap_err();
    assert_eq!(error.kind, OptimizationErrorKind::MissingContext);
    assert_eq!(error.to_string(), "TALA Nil requires a context");
}

#[test]
fn acquiring_using_and_releasing_work_guards_has_no_allocations() {
    let signal = || None;
    let cancellation = Some(Cancellation::Signal(&signal));
    let use_guards = |location, limit| {
        {
            let mut guard = WorkGuard::acquire(cancellation, location, limit).unwrap();
            guard.step().unwrap();
            black_box(guard.used());
        }
        {
            let mut guard =
                OptimizationWorkGuard::acquire(cancellation, location, limit.unsigned_abs())
                    .unwrap();
            guard.step().unwrap();
            black_box(guard.used());
        }
    };
    for _ in 0..4 {
        use_guards("Warm", 10);
    }

    // Verify instrumentation before treating a zero count as evidence.
    let control = allocation_counter::measure(|| {
        drop(black_box(Box::new(103_u64)));
    });
    assert!(control.count_total >= 1);
    let measured = allocation_counter::measure(|| {
        for _ in 0..200 {
            use_guards(black_box("Acquired"), black_box(100));
        }
    });
    assert_eq!(measured.count_total, 0);
}
