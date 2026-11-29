// SPDX-License-Identifier: MPL-2.0
// Replays the legacy-parity fixtures from pinned D2 internal/graphbounds/bounds_test.go.

use super::*;

fn observe_geometry(receipt: &mut Receipt, nodes: &[BoundsNode], indices: &[usize]) {
    let node_at = |index| nodes.get(index).copied();
    let mut work = WorkGuard::new(Cancellation::None, "GraphBoundsParity", 1_000_000_000).unwrap();
    for &index in indices {
        let actual = node_bounds(index, Some(indices), &node_at, &mut None, &mut work);
        assert!(actual.is_ok());
        receipt.record(&work, actual);
    }
    let actual = bounding_box(indices, node_at, &mut work);
    assert!(actual.is_ok());
    receipt.record(&work, actual);
    let actual = fixed_bounding_box(indices, node_at, &mut work);
    assert!(actual.is_ok());
    receipt.record(&work, actual);
}

const FIXTURES: &[crate::label_geometry::CaptionPosition] = &[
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
];

#[test]
fn guarded_geometry_matches_legacy_branches() {
    let mut receipt = Receipt::new();

    let mut multiple = placed(17.5, -11.25, 31.75, 42.25);
    multiple.loop_extents = LoopExtents {
        top: 3.5,
        bottom: 4.25,
        left: 5.75,
        right: 6.5,
    };
    multiple.decoration.is_multiple = true;
    let mut hexagon = placed(89.25, 63.5, 52.5, 27.75);
    hexagon.shape = Shape::Hexagon;
    hexagon.decoration.is_3d = true;
    observe_geometry(&mut receipt, &[multiple, hexagon], &[0, 1]);

    for &position in FIXTURES {
        let mut target = with_caption(placed(100.0, 100.0, 40.0, 30.0), position, 83.0, 19.0);
        target.decoration.icon_position = Some(position);
        observe_geometry(
            &mut receipt,
            &[target, placed(20.0, 20.0, 20.0, 20.0)],
            &[0, 1],
        );
        observe_geometry(&mut receipt, &[target], &[0]);
    }

    let frame = placed(0.0, 0.0, 500.0, 400.0);
    let mut first = placed(80.0, 30.0, 40.0, 30.0);
    first.fixed_origin = Some(Point { x: 10.0, y: 10.0 });
    first.owner = Some(0);
    let mut second = placed(150.0, 90.0, 35.0, 50.0);
    second.owner = Some(0);
    observe_geometry(&mut receipt, &[frame, first, second], &[1, 2]);
    observe_geometry(&mut receipt, &[], &[]);
    assert_eq!(receipt.counts, [94, 0, 0, 0]);
    assert_eq!(receipt.digest, 0xc648_fa8b_eb76_1ec7);

    let mut work = WorkGuard::new(Cancellation::None, "GraphBoundsParity", 1_000_000_000).unwrap();
    assert!(matches!(
        bounding_box(&[0], |_| Some(plain_node(20.0, 20.0)), &mut work),
        Err(BoundsError::Unplaced)
    ));
    let mut first = placed(0.0, 0.0, 20.0, 20.0);
    first.owner = Some(1);
    let mut second = placed(30.0, 0.0, 20.0, 20.0);
    second.owner = Some(0);
    let pair = [first, second];
    assert!(matches!(
        fixed_bounding_box(&[0], |index| pair.get(index).copied(), &mut work),
        Err(BoundsError::ContainerCycle)
    ));
}

#[test]
fn guarded_geometry_randomized_legacy_parity() {
    let mut receipt = Receipt::new();
    let mut rng = LegacyRand::new(0xb1a5);
    for _ in 0..300 {
        let count = 1 + pick(&mut rng, 8);
        let owner = (rng.intn(2) == 0).then_some(0);
        let mut nodes = Vec::with_capacity(count + usize::from(owner.is_some()));
        if owner.is_some() {
            nodes.push(placed(-100.0, -100.0, 1000.0, 1000.0));
        }
        let first = nodes.len();
        for _ in 0..count {
            nodes.push(random_node(&mut rng, owner));
        }
        let indices: Vec<_> = (first..nodes.len()).collect();
        observe_geometry(&mut receipt, &nodes, &indices);
    }
    let expected = if cfg!(target_arch = "aarch64") {
        0xeafc_2f70_7b6e_abc1
    } else {
        0xe5cd_6529_3804_4e13
    };
    assert_eq!(receipt.digest, expected);
}

fn random_node(rng: &mut LegacyRand, owner: Option<usize>) -> BoundsNode {
    let width = go_multiply_add(rng.float64(), 150.0, 5.0);
    let height = go_multiply_add(rng.float64(), 150.0, 5.0);
    let x = go_multiply_add(rng.float64(), 600.0, -300.0);
    let y = go_multiply_add(rng.float64(), 600.0, -300.0);
    let mut node = placed(x, y, width, height);
    node.owner = owner;
    node.loop_extents = LoopExtents {
        top: rng.float64() * 30.0,
        bottom: rng.float64() * 30.0,
        left: rng.float64() * 30.0,
        right: rng.float64() * 30.0,
    };
    match rng.intn(5) {
        0 => node.decoration.is_3d = true,
        1 => {
            node.shape = Shape::Hexagon;
            node.decoration.is_3d = true;
        }
        2 => node.decoration.is_multiple = true,
        _ => {}
    }
    if rng.intn(3) == 0 {
        let position = FIXTURES[pick(rng, FIXTURES.len())];
        let width = go_multiply_add(rng.float64(), 180.0, 1.0);
        let height = go_multiply_add(rng.float64(), 80.0, 1.0);
        node = with_caption(node, position, width, height);
    }
    if rng.intn(4) == 0 {
        node.decoration.icon_position = Some(FIXTURES[pick(rng, FIXTURES.len())]);
    }
    if rng.intn(7) == 0 {
        let left = go_multiply_add(rng.float64(), 100.0, x - 50.0);
        let top = go_multiply_add(rng.float64(), 100.0, y - 50.0);
        node.fixed_origin = Some(Point {
            x: x - left,
            y: y - top,
        });
    }
    node
}
