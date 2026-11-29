// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_resource_test,ovg_resource_stage_test}.go.

mod fastpath;
mod port_direction;
mod resources;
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

#[test]
fn source_ovg_batched_stage_matches_per_step() {
    let signal = || None;
    let mut random = GoRand::new(7);
    for trial in 0..200 {
        let stage_limit = random.int31n(3000);
        let own_limit = random.int31n(3000) as u64;
        let initial_work = random.int31n(stage_limit + 1) as u64;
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
    }
}
