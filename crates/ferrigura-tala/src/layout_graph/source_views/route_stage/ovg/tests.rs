// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_resource_test,ovg_resource_stage_test}.go.

mod fastpath;
mod port_direction;
mod resources;
mod scaling;
mod storage;
mod sweep;

use super::*;
use crate::go_rand::GoRand;

#[test]
fn source_ovg_default_resource_caps_match_pinned_go() {
    let limits = OvgBuildLimits::default();
    assert_eq!(limits.candidates, 1_000_000);
    assert_eq!(limits.nodes, 200_000);
    assert_eq!(limits.edges, 500_000);
    assert_eq!(limits.work, 250_000_000);
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut guard = SourceOvgBuild::new(Cancellation::None, limits, &stage).unwrap();
    guard.reserve_work(&mut stage, limits.work).unwrap();
    assert!(matches!(guard.step(&mut stage), Err(Error::WorkLimit)));
    assert_eq!(guard.usage(), [0, 0, 0, limits.work]);
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

fn hash_stage_work(digest: &mut u64, cells: impl IntoIterator<Item = u64>) {
    for cell in cells {
        *digest = (*digest ^ cell).wrapping_mul(1_099_511_628_211);
    }
}

#[test]
fn source_ovg_batched_stage_matches_per_step() {
    let signal = || None;
    let mut random = GoRand::new(7);
    let mut digest = FNV_OFFSET;
    let mut operations = 0;
    for trial in 0..200 {
        let stage_limit = random.int31n(3000);
        let own_limit = random.int31n(3000) as u64;
        let initial_work = random.int31n(stage_limit + 1) as u64;
        hash_stage_work(&mut digest, [stage_limit as u64, own_limit, initial_work]);
        let limits = OvgBuildLimits {
            work: own_limit,
            ..OvgBuildLimits::default()
        };
        let new_pair = |cancellation| {
            let mut stage = SourceRouteGuard::new(cancellation, stage_limit as u64).unwrap();
            stage.add(initial_work).unwrap();
            (
                SourceOvgBuild::new(cancellation, limits, &stage).unwrap(),
                stage,
            )
        };
        let (mut batched, mut batched_stage) = new_pair(Cancellation::Signal(&signal));
        let (mut reference, mut reference_stage) = new_pair(Cancellation::None);
        for operation in 0..400 {
            let bulk = random.int31n(10) == 0;
            let amount = random.int31n(40) as u64;
            let (got, expected) = if bulk {
                (
                    batched.reserve_work(&mut batched_stage, amount),
                    reference.reserve_work(&mut reference_stage, amount),
                )
            } else {
                (
                    batched.step(&mut batched_stage),
                    reference.step(&mut reference_stage),
                )
            };
            assert_eq!(got, expected, "trial {trial} operation {operation}");
            assert_eq!(batched.work, reference.work);
            assert_eq!(
                batched_stage.used() + batched.pending_stage_work,
                reference_stage.used()
            );
            let failure = match got {
                Ok(()) => 0,
                Err(Error::WorkLimit) if batched_stage.limit_refused() => 2,
                Err(Error::WorkLimit) => 1,
                Err(other) => panic!("unexpected OVG stage error: {other}"),
            };
            hash_stage_work(
                &mut digest,
                [
                    u64::from(bulk),
                    amount,
                    failure,
                    batched.work,
                    batched_stage.used() + batched.pending_stage_work,
                ],
            );
            operations += 1;
            if got.is_err() {
                break;
            }
        }
        batched.flush(&mut batched_stage).unwrap();
        assert_eq!(
            batched_stage.used(),
            reference_stage.used(),
            "trial {trial}"
        );
        hash_stage_work(&mut digest, [batched_stage.used()]);
    }
    assert_eq!(operations, 35_596);
    assert_eq!(digest, 0x6cee_9afb_2a49_5e85);
    println!("TALA_SOURCE_OVG_STAGE_WORK batched {operations} {digest:016x}");
}

#[test]
fn source_ovg_batches_against_current_stage_room() {
    #[derive(Clone, Copy)]
    enum Mode {
        Literal,
        Step,
        Batched,
    }

    let run = |mode, between: &[u64], steps| {
        let signal = || None;
        let cancellation = Cancellation::Signal(&signal);
        let mut stage = SourceRouteGuard::new(cancellation, 10_000).unwrap();
        let mut guard =
            SourceOvgBuild::new(cancellation, OvgBuildLimits::default(), &stage).unwrap();
        let result = (|| {
            for &charge in between {
                guard.flush(&mut stage)?;
                stage.add(charge)?;
                let mut done = 0;
                while done < steps {
                    let count = match mode {
                        Mode::Literal => {
                            guard.reserve_work(&mut stage, 1)?;
                            1
                        }
                        Mode::Step => {
                            guard.step(&mut stage)?;
                            1
                        }
                        Mode::Batched => {
                            let count = 7.min(steps - done);
                            guard.step_many(&mut stage, count)?;
                            count
                        }
                    };
                    done += count;
                }
            }
            guard.flush(&mut stage)
        })();
        (result, stage.used(), guard.work)
    };

    let cases: [(&[u64], u64, bool); 8] = [
        (&[9_990], 100, true),
        (&[100, 9_000, 601], 100, true),
        (&[100, 9_000, 600], 100, false),
        (&[5_000, 4_000, 700], 150, true),
        (&[0, 9_995], 3, true),
        (&[0, 9_994], 3, false),
        (&[3_000, 3_000, 1_001], 1_000, true),
        (&[1, 1, 1], 1_200, false),
    ];
    let mut digest = FNV_OFFSET;
    for (between, steps, fails) in cases {
        let expected = run(Mode::Literal, between, steps);
        assert_eq!(
            expected.0,
            if fails { Err(Error::WorkLimit) } else { Ok(()) }
        );
        for mode in [Mode::Step, Mode::Batched] {
            assert_eq!(run(mode, between, steps), expected, "{between:?}, {steps}");
        }
        hash_stage_work(&mut digest, [between.len() as u64, steps]);
        hash_stage_work(&mut digest, between.iter().copied());
        hash_stage_work(&mut digest, [u64::from(fails), expected.1, expected.2]);
    }
    assert_eq!(digest, 0x9a32_f5c4_e232_7b89);
    println!(
        "TALA_SOURCE_OVG_STAGE_WORK room {} {digest:016x}",
        cases.len()
    );
}
