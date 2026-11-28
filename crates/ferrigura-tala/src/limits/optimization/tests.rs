use std::cell::Cell;

use super::*;
use crate::go_rand::GoRand;

#[test]
fn optimization_rejects_arithmetic_overflow() {
    let mut guard = OptimizationWorkGuard::uncancellable("test", u64::MAX);
    assert_eq!(guard.add(u64::MAX), Ok(()));
    assert_eq!(
        guard.step().unwrap_err().kind,
        OptimizationErrorKind::ArithmeticOverflow
    );
    assert_eq!(guard.used(), u64::MAX);
    let mut guard = OptimizationWorkGuard::uncancellable("test", u64::MAX);
    assert_eq!(
        guard.add_product(u64::MAX, 2).unwrap_err().kind,
        OptimizationErrorKind::ArithmeticOverflow
    );
    assert_eq!(guard.used(), 0);
}

#[test]
fn optimization_treats_zero_as_zero_work() {
    let mut guard = OptimizationWorkGuard::uncancellable("test", 0);
    assert_eq!(
        guard.step().unwrap_err().kind,
        OptimizationErrorKind::Limit(0)
    );
    assert_eq!(guard.used(), 0);
}

#[test]
fn checked_uint64_arithmetic() {
    assert_eq!(40_u64.checked_add(2), Some(42));
    assert_eq!(u64::MAX.checked_add(1), None);
    assert_eq!(21_u64.checked_mul(2), Some(42));
    assert_eq!(u64::MAX.checked_mul(2), None);
}

#[test]
fn add_product_overflow_matches_division_test() {
    let mut random = GoRand::new(5);
    let u32_max = u64::from(u32::MAX);
    let mut values = vec![
        0,
        1,
        2,
        3,
        u32_max,
        u32_max + 1,
        u64::MAX,
        u64::MAX / 2,
        u64::MAX / 2 + 1,
        u64::MAX / 3,
    ];
    for _ in 0..2000 {
        values.push(random.uint64() >> random.int31n(64));
    }
    for &a in &values {
        for &b in &values[..64] {
            for (left, right) in [(a, b), (b, a)] {
                let mut guard = OptimizationWorkGuard::uncancellable("Product", u64::MAX);
                let got = guard.add_product(left, right);
                if left != 0 && right > u64::MAX / left {
                    assert_eq!(
                        got.unwrap_err().kind,
                        OptimizationErrorKind::ArithmeticOverflow
                    );
                    assert_eq!(guard.used(), 0);
                } else {
                    assert_eq!(got, Ok(()));
                    assert_eq!(guard.used(), left * right);
                }
            }
        }
    }
}

#[test]
fn optimization_shuffle_matches_math_rand() {
    // Pinned Go limits.Shuffle with seed 991. Each record captures the
    // permutation digest, charged draws, and next value from the same stream.
    let pinned = [
        (0, 0xcbf2_9ce4_8422_2325, 0, 6_708_121_414_662_375_381),
        (1, 0xa8c7_f832_281a_39c5, 0, 6_708_121_414_662_375_381),
        (2, 0x6925_58b0_5610_1a44, 1, 7_314_774_029_530_839_954),
        (3, 0x70c9_b821_0305_9f06, 2, 7_420_530_477_204_910_881),
        (10, 0x39bc_c11b_38de_7c64, 9, 8_041_617_062_267_906_751),
        (127, 0xf4f9_ad47_a82f_e15a, 126, 4_671_294_067_708_567_224),
        (1024, 0x9df3_4006_6d4a_1cd5, 1023, 3_411_132_043_274_254_794),
    ];
    for (count, pinned_digest, pinned_work, pinned_next) in pinned {
        let mut reference: Vec<u64> = (0..count).collect();
        let mut actual = reference.clone();
        let mut expected_random = GoRand::new(991);
        let mut actual_random = GoRand::new(991);
        let mut guard = OptimizationWorkGuard::uncancellable("test", MAX_OPTIMIZATION_WORK_UNITS);

        for index in (1..reference.len()).rev() {
            let (choice, _) =
                reference_shuffle_index(&mut expected_random, u32::try_from(index + 1).unwrap());
            reference.swap(index, usize::try_from(choice).unwrap());
        }
        actual_random.shuffle(&mut actual, || guard.step()).unwrap();

        assert_eq!(actual, reference, "count {count}");
        let actual_next = actual_random.int63();
        assert_eq!(actual_next, expected_random.int63(), "count {count}");
        assert_eq!(actual_next, pinned_next, "count {count}");
        assert_eq!(guard.used(), pinned_work, "count {count}");
        let digest = actual
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .fold(0xcbf2_9ce4_8422_2325_u64, |digest, byte| {
                (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        assert_eq!(digest, pinned_digest, "count {count}");
    }
}

#[test]
fn optimization_shuffle_retries_rejected_draw() {
    let bound = 1_431_655_766;
    let (seed, (expected, draws)) = (0..100)
        .map(|seed| (seed, reference_shuffle_index(&mut GoRand::new(seed), bound)))
        .find(|&(_, (_, draws))| draws > 1)
        .expect("deterministic rejected draw");

    let mut guard = OptimizationWorkGuard::uncancellable("test", MAX_OPTIMIZATION_WORK_UNITS);
    let actual = GoRand::new(seed)
        .uint32_below(bound, &mut || guard.step())
        .unwrap();
    assert_eq!(actual, expected);
    assert_eq!(guard.used(), draws);
}

fn reference_shuffle_index(random: &mut GoRand, bound: u32) -> (u32, u64) {
    let range = 1_u64 << 32;
    let bound = u64::from(bound);
    let mut draws = 0;
    loop {
        let draw = random.int63() >> 31;
        draws += 1;
        let value = draw * bound;
        if value % range >= range % bound {
            return (u32::try_from(value / range).unwrap(), draws);
        }
    }
}

#[test]
fn optimization_fast_path_matches_reference() {
    let mut random = GoRand::new(11);
    let limits = [
        0,
        1,
        63,
        64,
        65,
        127,
        128,
        1000,
        100_000,
        u64::MAX - 5,
        u64::MAX,
    ];
    for trial in 0..400 {
        let limit = limits[trial % limits.len()];
        let cancel_at = if trial % 3 == 0 {
            None
        } else {
            Some(2 + random.int31n(300))
        };
        let actual_polls = Cell::new(0);
        let reference_polls = Cell::new(0);
        let actual_poll = || {
            actual_polls.set(actual_polls.get() + 1);
            cancel_at
                .filter(|&cancel_at| actual_polls.get() >= cancel_at)
                .map(|_| CancelReason::Cancelled)
        };
        let reference_poll = || {
            reference_polls.set(reference_polls.get() + 1);
            if cancel_at.is_some_and(|cancel_at| reference_polls.get() >= cancel_at) {
                Err(OptimizationErrorKind::Cancelled(CancelReason::Cancelled))
            } else {
                Ok(())
            }
        };
        let mut actual =
            OptimizationWorkGuard::new(Cancellation::Poll(&actual_poll), "fast", limit).unwrap();
        let mut reference = 0_u64;
        assert_eq!(reference_poll(), Ok(()));
        for op in 0..4000 {
            let choice = random.int31n(100);
            let amount = match choice {
                0..70 => 1,
                70..85 => u64::try_from(random.int31n(70)).unwrap(),
                85..95 => u64::try_from(random.int31n(5000)).unwrap(),
                95..98 => u64::MAX - u64::try_from(random.int31n(3)).unwrap(),
                _ => (limit - reference)
                    .wrapping_add(u64::try_from(random.int31n(3)).unwrap())
                    .wrapping_sub(1),
            };
            let got = if choice < 70 {
                actual.step()
            } else {
                actual.add(amount)
            };
            let expected = add_reference(&mut reference, amount, limit, &reference_poll);
            assert_eq!(
                got.map_err(|error| error.kind),
                expected,
                "trial {trial} op {op}"
            );
            if let Err(error) = got {
                let expected_message = match expected.unwrap_err() {
                    OptimizationErrorKind::ArithmeticOverflow => {
                        "TALA optimization resource limit exceeded: fast work arithmetic overflow"
                            .to_owned()
                    }
                    OptimizationErrorKind::Limit(limit) => format!(
                        "TALA optimization resource limit exceeded: TALA fast work exceeds limit {limit}"
                    ),
                    OptimizationErrorKind::Cancelled(_) => "fast: context canceled".to_owned(),
                    OptimizationErrorKind::MissingContext => unreachable!("initialized guard"),
                };
                assert_eq!(error.to_string(), expected_message);
            }
            assert_eq!(actual.used(), reference, "trial {trial} op {op}");
            assert_eq!(
                actual_polls.get(),
                reference_polls.get(),
                "trial {trial} op {op}"
            );
        }
    }
}

fn add_reference(
    used: &mut u64,
    amount: u64,
    limit: u64,
    poll: &dyn Fn() -> Result<(), OptimizationErrorKind>,
) -> Result<(), OptimizationErrorKind> {
    if amount == 0 {
        return poll();
    }
    if u64::MAX - *used < amount {
        return Err(OptimizationErrorKind::ArithmeticOverflow);
    }
    let previous = *used;
    let next = previous + amount;
    if next > limit {
        return Err(OptimizationErrorKind::Limit(limit));
    }
    *used = next;
    if previous / STRIDE != next / STRIDE {
        poll()?;
    }
    Ok(())
}
