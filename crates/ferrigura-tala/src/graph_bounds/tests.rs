// SPDX-License-Identifier: MPL-2.0
// Replays TestPackValueBoundsMatchGraphbounds from D2 b463ea5,
// internal/packing/bounds_test.go, against the production bounds kernels.

use crate::Point;
use crate::geometry::Box;
use crate::go_rand::fixture_legacy::LegacyRand;
use crate::label_geometry::{
    CaptionAlignment::{Far, Middle, Near},
    CaptionPosition::{Bottom, Inside, Left, Right, Top},
};
use crate::layout_graph::{
    PackingDecoration, Shape, bounds::fixed_bounding_box_values, geometry::LoopExtents,
};
use crate::limits::{Cancellation, WorkErrorKind};
use crate::node_shape::PortShape;

use super::*;

mod legacy;

const POSITIONS: [crate::label_geometry::CaptionPosition; 13] = [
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
    const fn new() -> Self {
        Self {
            digest: 0xcbf2_9ce4_8422_2325,
            counts: [0; 4],
        }
    }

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
    let mut receipt = Receipt::new();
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

#[derive(Default)]
struct CountingGuard {
    used: i64,
    limit: Option<i64>,
    finishes: usize,
}

impl BoundsWork for CountingGuard {
    fn step(&mut self) -> Result<(), WorkError> {
        self.used += 1;
        if let Some(limit) = self.limit
            && self.used > limit
        {
            return Err(WorkError {
                location: "injected graph-bounds work",
                kind: WorkErrorKind::Limit(limit),
            });
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<(), WorkError> {
        self.finishes += 1;
        Ok(())
    }
}

fn placed(x: f64, y: f64, width: f64, height: f64) -> BoundsNode {
    BoundsNode {
        top_left: Some(Point { x, y }),
        ..plain_node(width, height)
    }
}

fn with_caption(
    node: BoundsNode,
    position: crate::label_geometry::CaptionPosition,
    width: f64,
    height: f64,
) -> BoundsNode {
    let mut node = node;
    node.decoration.label_position = Some(position);
    node.label_size = Some(Point {
        x: width,
        y: height,
    });
    node
}

#[test]
fn fixed_bounds_preserve_aggregate_work_accounting() {
    let nodes = [placed(0.0, 0.0, 20.0, 10.0), placed(40.0, 20.0, 30.0, 15.0)];
    let mut guard = CountingGuard::default();
    assert_eq!(
        fixed_bounding_box(&[0, 1], |index| nodes.get(index).copied(), &mut guard).unwrap(),
        (Point { x: 0.0, y: 0.0 }, Point { x: 70.0, y: 35.0 })
    );
    assert_eq!((guard.used, guard.finishes), (5, 3));

    let mut fixed = nodes;
    let origin = Point { x: -10.0, y: -8.0 };
    fixed[0].fixed_origin = Some(origin);
    let mut guard = CountingGuard::default();
    assert_eq!(
        fixed_bounding_box(&[0, 1], |index| fixed.get(index).copied(), &mut guard).unwrap(),
        (origin, Point { x: 70.0, y: 35.0 })
    );
    assert_eq!((guard.used, guard.finishes), (4, 2));

    let nodes = [
        with_caption(placed(100.0, 100.0, 40.0, 30.0), Left(Middle), 80.0, 10.0),
        placed(20.0, 100.0, 20.0, 20.0),
    ];
    let mut guard = CountingGuard {
        limit: Some(2),
        ..Default::default()
    };
    let result = node_bounds(
        0,
        Some(&[0, 1]),
        &|index| nodes.get(index).copied(),
        &mut None,
        &mut guard,
    );
    assert!(matches!(
        result,
        Err(BoundsError::Work(WorkError {
            location: "injected graph-bounds work",
            kind: WorkErrorKind::Limit(2)
        }))
    ));
    assert_eq!((guard.used, guard.finishes), (3, 0));
}

#[test]
fn outside_label_far_edge_is_included_in_bounds() {
    for (position, near, far) in [
        (
            Top(Near),
            Point { x: 90.0, y: -60.0 },
            Point { x: 280.0, y: 160.0 },
        ),
        (
            Left(Near),
            Point { x: -90.0, y: 100.0 },
            Point { x: 180.0, y: 260.0 },
        ),
    ] {
        let node = with_caption(placed(100.0, 100.0, 80.0, 60.0), position, 180.0, 150.0);
        let node_at = |index| (index == 0).then_some(node);
        let mut work =
            WorkGuard::new(Cancellation::None, "GraphBoundsParity", 1_000_000_000).unwrap();
        let direct = node_bounds(0, Some(&[0]), &node_at, &mut None, &mut work).unwrap();
        assert_eq!(direct, (near, far));
        assert_eq!(bounding_box(&[0], node_at, &mut work).unwrap(), direct);
        assert_eq!(
            fixed_bounding_box(&[0], node_at, &mut work).unwrap(),
            direct
        );
        let text = position.bounds(
            Box {
                x: 100.0,
                y: 100.0,
                width: 80.0,
                height: 60.0,
            },
            PortShape::Square,
            180.0,
            150.0,
        );
        assert!(near.x <= text.x && near.y <= text.y);
        assert!(far.x >= text.x + text.width && far.y >= text.y + text.height);
    }
}

#[test]
fn decorated_bounds_share_one_extrema_scan() {
    let positions = [Bottom(Middle), Left(Middle), Top(Middle), Right(Middle)];
    let nodes: Vec<_> = (0..384)
        .zip(positions.into_iter().cycle())
        .map(|(index, position)| {
            with_caption(
                placed(
                    f64::from(index % 24) * 100.5,
                    f64::from(index / 24) * 77.5,
                    64.0,
                    45.0,
                ),
                position,
                100.0,
                55.0,
            )
        })
        .collect();
    let indices: Vec<_> = (0..nodes.len()).collect();
    let mut guard = CountingGuard {
        limit: Some(768),
        ..Default::default()
    };
    assert_eq!(
        bounding_box(&indices, |index| nodes.get(index).copied(), &mut guard).unwrap(),
        (
            Point { x: -23.0, y: -65.0 },
            Point {
                x: 2486.0,
                y: 1273.0
            }
        )
    );
    assert_eq!((guard.used, guard.finishes), (768, 1));
}

#[test]
fn fixed_box_value_path_matches_legacy_and_all_pinned_scope_samples() {
    let positions = [
        Top(Near),
        Bottom(Far),
        Inside(Middle, Middle),
        Right(Middle),
    ];
    let mut fingerprint = 0xcbf2_9ce4_8422_2325_u64;
    for seed in 0..500 {
        let mut rng = LegacyRand::new(seed);
        let mut nodes = vec![placed(0.0, 0.0, 400.0, 400.0)];
        // The original Go fixture redraws the upper bound on every iteration.
        while nodes.len() - 1 < pick(&mut rng, 6) {
            let width = (1 + rng.intn(90)) as f64 + 0.5;
            let height = (1 + rng.intn(90)) as f64 + 0.25;
            let x = rng.intn(300) as f64 + 0.3;
            let y = rng.intn(300) as f64 - 0.7;
            let mut node = placed(x, y, width, height);
            node.owner = Some(0);
            if rng.intn(3) == 0 {
                let width = rng.intn(200) as f64;
                let height = rng.intn(40) as f64;
                let anchor = positions[pick(&mut rng, positions.len())];
                node = with_caption(node, anchor, width, height);
            }
            if rng.intn(4) == 0 {
                node.loop_extents.left = rng.intn(30) as f64;
                node.loop_extents.bottom = rng.intn(30) as f64;
            }
            if rng.intn(5) == 0 {
                node.fixed_origin = Some(Point {
                    x: x - rng.intn(50) as f64,
                    y: y - rng.intn(50) as f64,
                });
            }
            nodes.push(node);
        }
        let measured = (1..nodes.len()).collect::<Vec<_>>();
        let node_at = |index| nodes.get(index).copied();
        let actual = fixed_bounding_box_values(&measured, node_at).unwrap();
        let (min, max) = actual;
        assert_eq!(
            actual,
            fixed_bounding_box(&measured, node_at, &mut CountingGuard::default()).unwrap(),
            "seed {seed}"
        );
        for value in [min.x, min.y, max.x, max.y] {
            for byte in value.to_bits().to_le_bytes() {
                fingerprint = (fingerprint ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    assert_eq!(fingerprint, 0xc558_49c0_49e2_a2e5);
}
