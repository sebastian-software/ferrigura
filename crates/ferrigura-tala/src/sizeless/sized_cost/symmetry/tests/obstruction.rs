// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{symmetry_obstructed,symmetry_reference}_test.go.

use super::super::{Bounds, ObstructionBounds, SymmetryBody, SymmetryRays};
use crate::Point;
use crate::go_rand::GoRand;

type Candidate = Option<usize>;

#[derive(Clone, Copy)]
struct Record {
    origin: Option<Point>,
    width: f64,
    height: f64,
    parent: Option<usize>,
}

impl Record {
    fn bounds(self) -> Option<Bounds> {
        self.origin
            .map(|origin| Bounds::rectangle(origin, self.width, self.height))
    }

    fn body(self) -> SymmetryBody<usize> {
        SymmetryBody::new(self.parent, self.origin.unwrap(), self.width, self.height)
    }
}

struct Scene {
    records: Vec<Record>,
    foreign: usize,
}

impl Scene {
    fn random(random: &mut GoRand) -> Self {
        let foreign = 6 + random.int31n(30);
        let mut records = Vec::with_capacity(foreign + 1);
        for slot in 0..foreign {
            let width = size(random);
            let height = size(random);
            let origin = (random.int31n(12) != 0).then(|| point(random));
            let parent = (slot != 0 && random.int31n(4) == 0).then(|| random.int31n(slot));
            records.push(Record {
                origin,
                width,
                height,
                parent,
            });
        }
        records.push(Record {
            origin: Some(point(random)),
            width: 30.0,
            height: 30.0,
            parent: None,
        });
        Self { records, foreign }
    }

    fn positioned(&self, random: &mut GoRand) -> Candidate {
        (0..100)
            .map(|_| random.int31n(self.foreign))
            .find(|&slot| self.records[slot].origin.is_some())
    }

    fn pick_siblings(&self, random: &mut GoRand, center: usize) -> Vec<Candidate> {
        if random.int31n(3) == 0 {
            return self.records[..self.foreign]
                .iter()
                .enumerate()
                .filter_map(|(slot, node)| node.parent.is_none().then_some(Some(slot)))
                .collect();
        }
        (0..random.int31n(90))
            .map(|_| match random.int31n(25) {
                0 => None,
                1 => Some(self.foreign),
                2 => Some(center),
                _ => Some(random.int31n(self.foreign)),
            })
            .collect()
    }

    fn descends_from(&self, node: usize, ancestor: usize) -> bool {
        let mut parent = self.records[node].parent;
        while let Some(slot) = parent {
            if slot == ancestor {
                return true;
            }
            parent = self.records[slot].parent;
        }
        false
    }

    fn run(
        &self,
        rays: &SymmetryRays,
        endpoints: [usize; 3],
        siblings: [&[Candidate]; 2],
        poll: impl FnMut() -> Result<(), ()>,
    ) -> Result<bool, ()> {
        rays.obstructed(
            siblings,
            |slot| Ok(slot.and_then(|slot| self.records[slot].bounds())),
            |slot| {
                let slot = slot.expect("positioned candidates have an identity");
                slot != self.foreign
                    && !endpoints.contains(&slot)
                    && !endpoints
                        .iter()
                        .any(|&end| self.descends_from(end, slot) || self.descends_from(slot, end))
            },
            poll,
        )
    }

    fn reference(
        &self,
        endpoints: [usize; 3],
        siblings: [&[Candidate]; 2],
        mut poll: impl FnMut() -> Result<(), ()>,
    ) -> Result<bool, ()> {
        let bodies = endpoints.map(|id| self.records[id].body());
        let [center, a, b] = bodies.map(|body| body.center);
        let [first, second, third] = bodies.map(|body| ObstructionBounds::new(Some(body.bounds)));
        let envelope = first.including(second).including(third);
        for list in siblings {
            for (index, &obstacle) in list.iter().enumerate() {
                if index.is_multiple_of(64) {
                    poll()?;
                }
                let Some(obstacle) = obstacle else { continue };
                let Some(body) = self.records[obstacle].bounds() else {
                    continue;
                };
                if obstacle == self.foreign
                    || endpoints.contains(&obstacle)
                    || envelope.excludes(Some(body))
                {
                    continue;
                }
                if endpoints
                    .iter()
                    .any(|&end| self.descends_from(end, obstacle))
                    || endpoints
                        .iter()
                        .any(|&end| self.descends_from(obstacle, end))
                {
                    continue;
                }
                if body.blocks(center, a) || body.blocks(center, b) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

fn point(random: &mut GoRand) -> Point {
    Point {
        x: coordinate(random),
        y: coordinate(random),
    }
}

fn coordinate(random: &mut GoRand) -> f64 {
    match random.int31n(40) {
        0 => f64::NAN,
        1 if random.int31n(2) == 0 => f64::INFINITY,
        1 => f64::NEG_INFINITY,
        2 => f64::MAX / 2.0,
        _ => as_float(random.int31n(60)) * 10.0,
    }
}

fn size(random: &mut GoRand) -> f64 {
    match random.int31n(40) {
        0 => -as_float(random.int31n(5)) * 10.0,
        1 => f64::NAN,
        _ => as_float(1 + random.int31n(8)) * 10.0,
    }
}

fn as_float(value: usize) -> f64 {
    f64::from(u32::try_from(value).unwrap())
}

fn cancel_after(remaining: &mut usize) -> Result<(), ()> {
    *remaining = remaining.checked_sub(1).ok_or(())?;
    Ok(())
}

fn mix(digest: &mut u64, values: &[usize]) {
    for &value in values {
        *digest = (*digest ^ u64::try_from(value).unwrap()).wrapping_mul(0x100_0000_01b3);
    }
}

#[test]
fn sibling_obstruction_scan_matches_go_boxes_and_cancellation_points() {
    let mut random = GoRand::new(7);
    let (mut compared, mut blocked, mut cancellations) = (0, 0, 0);
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    for trial in 0..3_000 {
        let scene = Scene::random(&mut random);
        let [Some(center), Some(a), Some(b)] = [
            scene.positioned(&mut random),
            scene.positioned(&mut random),
            scene.positioned(&mut random),
        ] else {
            continue;
        };
        let endpoints = [center, a, b];
        let lists = [
            scene.pick_siblings(&mut random, center),
            scene.pick_siblings(&mut random, center),
        ];
        let siblings = lists.each_ref().map(Vec::as_slice);
        let rays = SymmetryRays::new(endpoints.map(|slot| scene.records[slot].body()));
        let want = scene.reference(endpoints, siblings, || Ok(()));
        let actual = scene.run(&rays, endpoints, siblings, || Ok(()));
        assert_eq!(actual, want, "trial {trial}");
        let hit = actual.unwrap();
        compared += 1;
        blocked += usize::from(hit);
        mix(
            &mut digest,
            &[trial, lists[0].len(), lists[1].len(), usize::from(hit)],
        );

        if lists[0].len() + lists[1].len() > 64 {
            for after in [0, 1, 2, random.int31n(4)] {
                let (mut want_remaining, mut actual_remaining) = (after, after);
                let want =
                    scene.reference(endpoints, siblings, || cancel_after(&mut want_remaining));
                let actual = scene.run(&rays, endpoints, siblings, || {
                    cancel_after(&mut actual_remaining)
                });
                assert_eq!(
                    (actual, actual_remaining),
                    (want, want_remaining),
                    "trial {trial}, cancel after {after}"
                );
                cancellations += 1;
                mix(
                    &mut digest,
                    &[
                        after,
                        usize::from(actual == Ok(true)),
                        usize::from(actual.is_err()),
                        actual_remaining,
                    ],
                );
            }
        }
    }
    assert!(compared >= 1_000 && blocked >= 50 && compared - blocked >= 50);
    assert_eq!((compared, blocked, cancellations), (3_000, 1_263, 6_384));
    assert_eq!(digest, 0x6461_1db5_5fb0_a01e);
}
