// SPDX-License-Identifier: MPL-2.0
// Replays TestPackValueBoundsMatchGraphbounds from D2 b463ea5,
// internal/packing/bounds_test.go, against the production bounds kernels.

use crate::go_rand::fixture_legacy::LegacyRand;
use crate::labeling::{
    CaptionAlignment::{Far, Middle, Near},
    CaptionPosition::{Bottom, Inside, Left, Right, Top},
};
use crate::limits::{Cancellation, WorkErrorKind};

use super::*;

const POSITIONS: [crate::labeling::CaptionPosition; 13] = [
    Top(Near),
    Top(Middle),
    Top(Far),
    Left(Near),
    Left(Middle),
    Left(Far),
    Right(Near),
    Right(Middle),
    Right(Far),
    Bottom(Near),
    Bottom(Middle),
    Bottom(Far),
    Inside(Middle, Middle),
];

struct Fixture {
    nodes: Vec<BoundsNode>,
    measure: Vec<usize>,
    extra_limit: i64,
}

impl Fixture {
    fn new(rng: &mut LegacyRand) -> Self {
        let count = pick(rng, 9);
        let depth = pick(rng, 4);
        let mut nodes = Vec::with_capacity(depth + count);
        for index in 0..depth {
            let mut container = plain_node(900.0, 900.0);
            container.top_left = Some(Point {
                x: -400.0,
                y: -400.0,
            });
            container.owner = index.checked_sub(1);
            nodes.push(container);
        }
        if depth > 1 && rng.intn(10) == 0 {
            nodes[0].owner = Some(depth - 1);
        }
        let mut measure = Vec::with_capacity(count);
        for index in depth..depth + count {
            let width = 5.0 + (rng.float64() * 150.0).round();
            let height = 5.0 + (rng.float64() * 150.0).round();
            let mut node = plain_node(width, height);
            if rng.intn(15) != 0 {
                node.top_left = Some(Point {
                    x: coordinate(rng),
                    y: coordinate(rng),
                });
            }
            if depth > 0 && rng.intn(3) != 0 {
                node.owner = Some(pick(rng, depth));
            }
            if rng.intn(2) == 0 {
                node.loop_extents = LoopExtents {
                    top: rng.float64() * 30.0,
                    bottom: rng.float64() * 30.0,
                    left: rng.float64() * 30.0,
                    right: rng.float64() * 30.0,
                };
            }
            match rng.intn(5) {
                0 => node.decoration.is_3d = true,
                1 => {
                    node.shape = Shape::Hexagon;
                    node.decoration.is_3d = true;
                }
                2 => node.decoration.is_multiple = true,
                _ => {}
            }
            if rng.intn(2) == 0 {
                node.decoration.label_position = Some(POSITIONS[pick(rng, POSITIONS.len())]);
                node.label_size = Some(Point {
                    x: go_multiply_add(rng.float64(), 180.0, 1.0),
                    y: go_multiply_add(rng.float64(), 80.0, 1.0),
                });
            }
            if rng.intn(4) == 0 {
                node.decoration.icon_position = Some(POSITIONS[pick(rng, POSITIONS.len())]);
            }
            if let Some(position) = node.top_left
                && rng.intn(5) == 0
            {
                let fixed = Point {
                    x: go_multiply_add(rng.float64(), 100.0, position.x - 50.0),
                    y: go_multiply_add(rng.float64(), 100.0, position.y - 50.0),
                };
                node.fixed_origin = Some(Point {
                    x: position.x - fixed.x,
                    y: position.y - fixed.y,
                });
            }
            nodes.push(node);
            measure.push(index);
            if rng.intn(12) == 0 {
                measure.push(index);
            }
        }
        Self {
            nodes,
            measure,
            extra_limit: i64::try_from(rng.intn(60)).unwrap(),
        }
    }
}

fn plain_node(width: f64, height: f64) -> BoundsNode {
    BoundsNode {
        top_left: None,
        width,
        height,
        owner: None,
        shape: Shape::Square,
        fixed_origin: None,
        loop_extents: LoopExtents::default(),
        label_size: None,
        decoration: PackingDecoration::default(),
        only_child: false,
    }
}

fn pick(rng: &mut LegacyRand, bound: usize) -> usize {
    usize::try_from(rng.intn(bound as u64)).unwrap()
}

fn coordinate(rng: &mut LegacyRand) -> f64 {
    match rng.intn(40) {
        0 => f64::NAN,
        1 => -0.0,
        2 => f64::INFINITY,
        _ => go_multiply_add(rng.float64(), 600.0, -300.0).round() + rng.intn(4) as f64 / 4.0,
    }
}

// Go 1.27.4 contracts these generator expressions on arm64. Baseline
// amd64 evaluates the product separately before adding. The bounds
// implementation receives the resulting values without contraction.
fn go_multiply_add(value: f64, multiplier: f64, addend: f64) -> f64 {
    if cfg!(target_arch = "aarch64") {
        value.mul_add(multiplier, addend)
    } else {
        addend + value * multiplier
    }
}

struct Receipt {
    digest: u64,
    counts: [usize; 4],
}

impl Receipt {
    fn cell(&mut self, value: u64) {
        self.digest = (self.digest ^ value).wrapping_mul(0x0100_0000_01b3);
    }

    fn record(&mut self, work: &WorkGuard<'_>, measure: Measure) {
        self.cell(u64::try_from(work.used()).unwrap());
        let tag = match &measure {
            Ok(_) => 0,
            Err(BoundsError::Work(error)) if matches!(error.kind, WorkErrorKind::Limit(_)) => 1,
            Err(BoundsError::Unplaced) => 2,
            Err(BoundsError::ContainerCycle) => 3,
            Err(error) => panic!("unexpected failure: {error:?}"),
        };
        self.counts[tag] += 1;
        self.cell(tag as u64);
        if let Ok((min, max)) = measure {
            for number in [min.x, min.y, max.x, max.y] {
                self.cell(if number.is_nan() {
                    0x7ff8_0000_0000_0000
                } else {
                    number.to_bits()
                });
            }
        }
    }

    fn compare(&mut self, fixture: &Fixture, limit: i64) {
        let node_at = |index| fixture.nodes.get(index).copied();
        let new_guard = || WorkGuard::new(Cancellation::None, "BinPack", limit).unwrap();
        for &index in &fixture.measure {
            for peers in [Some(fixture.measure.as_slice()), None] {
                let mut work = new_guard();
                let measure = node_bounds(index, peers, &node_at, &mut None, &mut work);
                self.record(&work, measure);
            }
        }
        let mut work = new_guard();
        let measure = bounding_box(&fixture.measure, node_at, &mut work);
        self.record(&work, measure);
        let mut work = new_guard();
        let measure = fixed_bounding_box(&fixture.measure, node_at, &mut work);
        self.record(&work, measure);
    }
}

#[test]
fn pack_value_bounds_match_graphbounds() {
    let mut rng = LegacyRand::new(0x7a1a3);
    let mut receipt = Receipt {
        digest: 0xcbf2_9ce4_8422_2325,
        counts: [0; 4],
    };
    for _ in 0..600 {
        let fixture = Fixture::new(&mut rng);
        for limit in [1 << 40, 0, 1, 2, 3, 5, 8, 13, fixture.extra_limit] {
            receipt.compare(&fixture, limit);
        }
    }
    assert_eq!(receipt.counts, [36_861, 15_433, 4_040, 42]);
    // Go 1.27.4 at the pinned source, using the original generator and
    // both of its bounds implementations. Preserve signed zeros and
    // normalize only the NaN payloads allowed by that test.
    let expected = if cfg!(target_arch = "aarch64") {
        0x4c9b_1d4a_97ca_3486
    } else {
        0x7e06_5060_d3de_11f6
    };
    assert_eq!(
        receipt.digest, expected,
        "bounds receipt = {:016x}",
        receipt.digest
    );
    let [pass, limit, unplaced, cycle] = receipt.counts;
    println!(
        "TALA packing bounds {:016x} [{pass} {limit} {unplaced} {cycle}]",
        receipt.digest
    );
}
