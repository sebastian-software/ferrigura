use super::super::{Rectangle, TextOwner};
use super::geometry::{ParallelLeg, contacts_preserved, parallel_clearance};
use super::*;
use crate::layout_graph::Appearance;

const BEFORE: [[f64; 2]; 6] = [
    [100.0, 250.0],
    [200.0, 250.0],
    [200.0, 150.0],
    [400.0, 150.0],
    [400.0, 50.0],
    [500.0, 50.0],
];
const AFTER: [[f64; 2]; 4] = [[100.0, 250.0], [400.0, 250.0], [400.0, 50.0], [500.0, 50.0]];

fn node(x: f64, y: f64, width: f64, height: f64) -> NodeGeometry {
    NodeGeometry {
        id: String::new(),
        x,
        y,
        width,
        height,
    }
}

fn nodes() -> Vec<NodeGeometry> {
    vec![
        node(0.0, 200.0, 100.0, 100.0),
        node(500.0, 0.0, 100.0, 100.0),
    ]
}

fn edge(owners: [usize; 2]) -> OrdinaryEdge {
    OrdinaryEdge {
        owners,
        arrowheads: Default::default(),
        appearance: Appearance::default(),
        invisible: false,
    }
}

fn points(input: &[[f64; 2]]) -> Vec<Point> {
    input.iter().map(|&[x, y]| Point { x, y }).collect()
}

#[test]
fn shortcut_removes_monotone_staircase_bends_exactly_as_pinned_go() {
    for transpose in [false, true] {
        let mut nodes = nodes();
        let mut before = points(&BEFORE);
        let mut after = points(&AFTER);
        if transpose {
            for node in &mut nodes {
                std::mem::swap(&mut node.x, &mut node.y);
            }
            for point in before.iter_mut().chain(&mut after) {
                std::mem::swap(&mut point.x, &mut point.y);
            }
        }
        assert_eq!(bends(&before), 4);
        assert_eq!(length(&before), length(&after));
        let mut paths = [before.clone()];
        let mut work = usize::MAX;
        for _ in 0..2 {
            shortcut_edge_routes(
                &nodes,
                &[edge([0, 1])],
                &mut paths,
                &[false],
                &[],
                &mut work,
            )
            .unwrap();
            assert_eq!(paths[0], after);
        }
        assert_eq!(paths[0].first(), before.first());
        assert_eq!(paths[0].last(), before.last());
    }
}

#[test]
fn shortcut_rejects_obstacles_labels_and_bad_ports() {
    for reason in ["node", "label", "node wall", "reversed port", "short port"] {
        let mut nodes = nodes();
        let mut candidate = points(&AFTER);
        let mut texts = Vec::new();
        match reason {
            "node" => nodes.push(node(280.0, 230.0, 40.0, 40.0)),
            "label" => texts.push(PositionedText {
                owner: TextOwner::Node(0),
                area: Rectangle {
                    x: 280.0,
                    y: 230.0,
                    width: 40.0,
                    height: 40.0,
                },
            }),
            "node wall" => nodes.push(node(280.0, 280.0, 40.0, 40.0)),
            "reversed port" => {
                candidate[1].x = 60.0;
                candidate[2].x = 60.0;
            }
            "short port" => {
                candidate[1].x = 120.0;
                candidate[2].x = 120.0;
            }
            _ => unreachable!(),
        }
        let mut work = usize::MAX;
        assert!(
            !candidate_safe(
                RouteObstacles::flat(&nodes, &[edge([0, 1])]),
                0,
                &[points(&BEFORE)],
                &candidate,
                &texts,
                true,
                &mut work
            )
            .unwrap(),
            "{reason}"
        );
    }
}

#[test]
fn shortcut_keeps_short_unchanged_legs_and_rejects_new_tiny_jogs() {
    let before = points(&[
        [100.0, 250.0],
        [200.0, 250.0],
        [200.0, 150.0],
        [300.0, 150.0],
        [300.0, 60.0],
        [400.0, 60.0],
        [400.0, 50.0],
        [500.0, 50.0],
    ]);
    for x in [400.0, 350.0] {
        let points = points(&[
            [100.0, 250.0],
            [300.0, 250.0],
            [300.0, 60.0],
            [x, 60.0],
            [x, 50.0],
            [500.0, 50.0],
        ]);
        let mut work = usize::MAX;
        assert_eq!(
            candidate_safe(
                RouteObstacles::flat(&nodes(), &[edge([0, 1])]),
                0,
                std::slice::from_ref(&before),
                &points,
                &[],
                true,
                &mut work
            ),
            Ok(x == 400.0)
        );
    }
}

#[test]
fn shortcut_compares_route_contacts_geometrically() {
    let before = points(&BEFORE);
    let after = points(&AFTER);
    for (other, expected) in [
        ([[300.0, 220.0], [300.0, 280.0]], false),
        ([[300.0, 250.0], [300.0, 300.0]], false),
        ([[300.0, 250.0], [350.0, 250.0]], false),
        ([[150.0, 250.0], [350.0, 250.0]], false),
        ([[150.0, 250.0], [180.0, 250.0]], true),
        ([[150.0, 220.0], [150.0, 280.0]], true),
        ([[250.0, 300.0], [350.0, 300.0]], true),
    ] {
        let mut work = usize::MAX;
        assert_eq!(
            contacts_preserved(&before, &after, &points(&other), &mut work),
            Ok(expected)
        );
    }
}

#[test]
fn shortcut_does_not_turn_shared_corners_into_through_crossings() {
    let before = points(&[
        [0.0, 0.0],
        [100.0, 0.0],
        [100.0, 100.0],
        [200.0, 100.0],
        [200.0, 200.0],
        [300.0, 200.0],
        [300.0, 300.0],
    ]);
    let after = points(&[[0.0, 0.0], [300.0, 0.0], [300.0, 300.0]]);
    for other in [
        points(&[[100.0, -100.0], [100.0, 300.0]]),
        points(&[[100.0, -100.0], [100.0, 0.0], [100.0, 300.0]]),
    ] {
        let mut work = usize::MAX;
        assert_eq!(
            contacts_preserved(&before, &after, &other, &mut work),
            Ok(false)
        );
    }
}

#[test]
fn shortcut_preserves_parallel_route_clearance() {
    let mut nodes = nodes();
    nodes.extend([
        node(600.0, 170.0, 20.0, 20.0),
        node(600.0, 220.0, 20.0, 20.0),
    ]);
    for x in [401.0, 440.0] {
        let paths = [
            points(&BEFORE),
            points(&[[600.0, 180.0], [x, 180.0], [x, 230.0], [600.0, 230.0]]),
        ];
        let mut work = usize::MAX;
        assert_eq!(
            candidate_safe(
                RouteObstacles::flat(&nodes, &[edge([0, 1]), edge([2, 3])]),
                0,
                &paths,
                &points(&AFTER),
                &[],
                true,
                &mut work
            ),
            Ok(x == 440.0)
        );
    }
}

#[test]
fn shortcut_preserves_old_shared_port_geometry_but_not_a_new_tiny_clearance() {
    let paths = [
        points(&BEFORE),
        points(&[
            [100.0, 250.0],
            [200.0, 250.0],
            [200.0, 350.0],
            [500.0, 350.0],
            [500.0, 50.0],
        ]),
    ];
    for y in [250.0, 251.0] {
        let mut work = usize::MAX;
        let leg = ParallelLeg::from_pair(&points(&[[100.0, y], [400.0, y]]));
        assert_eq!(
            parallel_clearance(&paths, 0, leg, &mut work),
            Ok(y == 250.0)
        );
    }
}

#[test]
fn shortcut_skips_labeled_routes_mixed_directions_and_oversized_inputs() {
    let route = points(&BEFORE);
    let mut paths = [route.clone()];
    let mut work = usize::MAX;
    shortcut_edge_routes(
        &nodes(),
        &[edge([0, 1])],
        &mut paths,
        &[true],
        &[],
        &mut work,
    )
    .unwrap();
    assert_eq!(paths[0], route);
    let mut paths = [route.clone(), points(&[[0.0, 250.0], [4.0, 700.0]])];
    shortcut_edge_routes(
        &nodes(),
        &[edge([0, 1]), edge([1, 0])],
        &mut paths,
        &[false; 2],
        &[],
        &mut work,
    )
    .unwrap();
    assert_eq!(paths[0], route);
    let mut paths = [route.clone(), vec![Point { x: 0.0, y: 250.0 }; 256]];
    shortcut_edge_routes(
        &nodes(),
        &[edge([0, 1]), edge([1, 0])],
        &mut paths,
        &[false; 2],
        &[],
        &mut 0,
    )
    .unwrap();
    assert_eq!(paths[0], route);
}

#[test]
fn shortcut_work_exhaustion_after_a_useful_mutation_restores_every_route() {
    let input = [
        points(&BEFORE),
        points(&BEFORE.map(|[x, y]| [x + 1_000.0, y])),
    ];
    let mut drawing = nodes();
    drawing.extend([
        node(1_000.0, 200.0, 100.0, 100.0),
        node(1_500.0, 0.0, 100.0, 100.0),
    ]);
    let edges = [edge([0, 1]), edge([2, 3])];

    let mut paths = input.clone();
    let mut completed_work = usize::MAX;
    shortcut_edge_routes(
        &drawing,
        &edges,
        &mut paths,
        &[false; 2],
        &[],
        &mut completed_work,
    )
    .unwrap();
    assert_eq!(paths[0], points(&AFTER));
    assert_eq!(paths[1], points(&AFTER.map(|[x, y]| [x + 1_000.0, y])));

    let mut paths = input.clone();
    let mut work = usize::MAX - completed_work - 1;
    assert_eq!(
        shortcut_stage(
            RouteObstacles::flat(&drawing, &edges),
            &mut paths,
            &[false; 2],
            &[],
            ShortcutInventory::default(),
            INSPECTION_LIMIT,
            &mut GuardedScan::new(&mut work, Cancellation::None),
        ),
        Err(RouteStageFailure::Routing(Error::WorkLimit))
    );
    assert_eq!(paths, input);
    let mut work = usize::MAX - completed_work - 1;
    shortcut_edge_routes(&drawing, &edges, &mut paths, &[false; 2], &[], &mut work).unwrap();
    assert_eq!(paths, input);
}

#[test]
fn shortcut_envelope_of_eight_staircases_honors_the_pinned_budget() {
    let mut drawing = Vec::new();
    let mut edges = Vec::new();
    let mut before = Vec::new();
    for index in 0..8 {
        let y = f64::from(index) * 2000.0;
        let offset = drawing.len();
        drawing.push(node(0.0, y, 100.0, 100.0));
        drawing.push(node(1700.0, y + 1500.0, 100.0, 100.0));
        edges.push(edge([offset, offset + 1]));
        let mut point = Point {
            x: 100.0,
            y: y + 50.0,
        };
        let mut path = vec![point];
        for leg in 0..31 {
            if leg % 2 == 0 {
                point.x += 100.0;
            } else {
                point.y += 100.0;
            }
            path.push(point);
        }
        before.push(path);
    }
    assert_eq!(before.iter().map(Vec::len).sum::<usize>(), INPUT_LIMIT);
    let mut after = before.clone();
    let mut work = 10_000;
    assert_eq!(
        shortcut_stage(
            RouteObstacles::flat(&drawing, &edges),
            &mut after,
            &[false; 8],
            &[],
            ShortcutInventory::default(),
            INSPECTION_LIMIT,
            &mut GuardedScan::new(&mut work, Cancellation::None),
        ),
        Err(RouteStageFailure::Routing(Error::WorkLimit))
    );
    assert_eq!(after, before);
}

#[test]
fn shortcut_preserves_all_label_owners_and_open_inventories() {
    let nodes = nodes();
    let edges = [edge([0, 1])];
    let external = [vec![0, 1], vec![0]];
    let original = [points(&BEFORE)];
    for kind in [
        "main label",
        "source label",
        "target label",
        "external edge",
    ] {
        let mut paths = original.clone();
        let label = PositionedText {
            owner: TextOwner::Edge(0),
            area: Rectangle {
                x: 900.0,
                y: 900.0,
                width: 40.0,
                height: 20.0,
            },
        };
        let labels = [label];
        let texts = if matches!(kind, "source label" | "target label") {
            &labels[..]
        } else {
            &[]
        };
        let node_edges = (kind == "external edge").then_some(external.as_slice());
        shortcut_edge_routes_with_cancellation(
            ShortcutRoutes {
                nodes: &nodes,
                edges: &edges,
                labeled_edges: &[kind == "main label"],
                texts,
                inventory: ShortcutInventory {
                    node_edges,
                    ..ShortcutInventory::default()
                },
            },
            &mut paths,
            &mut 50_000_000,
            Cancellation::None,
        )
        .unwrap();
        assert_eq!(paths, original, "{kind}");
    }
}

#[test]
fn shortcut_cancellation_at_publication_rolls_back_useful_candidate() {
    use crate::limits::CancelReason;
    use std::cell::Cell;

    let nodes = nodes();
    let edges = [edge([0, 1])];
    let options = || ShortcutRoutes {
        nodes: &nodes,
        edges: &edges,
        labeled_edges: &[false],
        texts: &[],
        inventory: ShortcutInventory::default(),
    };
    let mut accepted = [points(&BEFORE)];
    let polls = Cell::new(0);
    let observe = || {
        polls.set(polls.get() + 1);
        None
    };
    shortcut_edge_routes_with_cancellation(
        options(),
        &mut accepted,
        &mut 50_000_000,
        Cancellation::Poll(&observe),
    )
    .unwrap();
    assert_eq!(accepted, [points(&AFTER)]);
    let before_publish = polls.get();
    assert!(before_publish > 1);

    let original = [points(&BEFORE)];
    let mut paths = original.clone();
    let allocation = paths[0].as_ptr();
    polls.set(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == before_publish).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        shortcut_edge_routes_with_cancellation(
            options(),
            &mut paths,
            &mut 50_000_000,
            Cancellation::Poll(&cancel)
        ),
        Err(Error::Cancelled)
    );
    assert_eq!(paths, original);
    assert_eq!(paths[0].as_ptr(), allocation);
    assert_eq!(polls.get(), before_publish);
}

#[test]
fn shortcut_admission_checks_cancellation_without_oversized_allocation() {
    use crate::limits::CancelReason;

    let nodes = (0..=INPUT_LIMIT)
        .map(|_| node(0.0, 0.0, 20.0, 20.0))
        .collect::<Vec<_>>();
    let options = || ShortcutRoutes {
        nodes: &nodes,
        edges: &[],
        labeled_edges: &[],
        texts: &[],
        inventory: ShortcutInventory::default(),
    };
    let result = allocation_counter::measure(|| {
        let mut work = 100_000;
        assert_eq!(
            shortcut_edge_routes_with_cancellation(
                options(),
                &mut [],
                &mut work,
                Cancellation::None
            ),
            Ok(())
        );
        assert_eq!(work, 100_000);
    });
    assert_eq!(result.count_total, 0);
    let cancelled = || Some(CancelReason::Cancelled);
    assert_eq!(
        shortcut_edge_routes_with_cancellation(
            options(),
            &mut [],
            &mut 100_000,
            Cancellation::Signal(&cancelled)
        ),
        Err(Error::Cancelled)
    );

    let edges = [edge([0, 1])];
    assert_eq!(
        shortcut_edge_routes_with_cancellation(
            ShortcutRoutes {
                nodes: &[],
                edges: &edges,
                labeled_edges: &[false],
                texts: &[],
                inventory: ShortcutInventory::default(),
            },
            &mut [points(&BEFORE)],
            &mut 100_000,
            Cancellation::None,
        ),
        Err(Error::InvalidGraph)
    );
    let obstacles = RouteObstacles::flat(&nodes[..2], &edges);
    let mut routes = [points(&BEFORE)];
    let mut remaining = 1;
    assert_eq!(
        shortcut_stage(
            obstacles,
            &mut routes,
            &[false],
            &[],
            ShortcutInventory::default(),
            INSPECTION_LIMIT,
            &mut GuardedScan::new(&mut remaining, Cancellation::None)
        ),
        Err(RouteStageFailure::Routing(Error::WorkLimit))
    );
    assert_eq!(routes, [points(&BEFORE)]);
}

#[test]
fn shortcut_observes_curved_routes_and_tree_membership() {
    let nodes = nodes();
    let edges = [edge([0, 1]), edge([0, 1])];
    let original = [
        points(&BEFORE),
        points(&[
            [100.0, 250.0],
            [100.0, 400.0],
            [500.0, 400.0],
            [500.0, 50.0],
        ]),
    ];
    for inventory in [
        ShortcutInventory {
            curved_edges: &[true, false],
            ..ShortcutInventory::default()
        },
        ShortcutInventory {
            curved_edges: &[false, true],
            ..ShortcutInventory::default()
        },
        ShortcutInventory {
            tree_nodes: &[true, false],
            ..ShortcutInventory::default()
        },
        ShortcutInventory {
            tree_nodes: &[false, true],
            ..ShortcutInventory::default()
        },
    ] {
        let mut paths = original.clone();
        let inputs = ShortcutRoutes {
            nodes: &nodes,
            edges: &edges,
            labeled_edges: &[false; 2],
            texts: &[],
            inventory,
        };
        shortcut_edge_routes_with_cancellation(
            inputs,
            &mut paths,
            &mut 50_000_000,
            Cancellation::None,
        )
        .unwrap();
        assert_eq!(paths, original);
    }
}

#[test]
fn shortcut_gives_each_inspection_its_own_limit_and_propagates_exhaustion() {
    let nodes = nodes();
    let edges = [edge([0, 1])];
    let obstacles = RouteObstacles::flat(&nodes, &edges);
    let original = [points(&BEFORE)];
    let expected = [points(&AFTER)];
    let mut remaining = 50_000_000;
    let mut work = GuardedScan::new(&mut remaining, Cancellation::None);
    let minimum_inspection_budget = |paths: &[Vec<Point>]| {
        (1..100)
            .find(|&limit| inspect(obstacles, paths, &[], limit, &work).is_ok())
            .unwrap()
    };
    let before_units = minimum_inspection_budget(&original);
    let after_units = minimum_inspection_budget(&expected);
    let inspection_budget = before_units.max(after_units);
    let mut paths = original.clone();
    shortcut_stage(
        obstacles,
        &mut paths,
        &[false],
        &[],
        ShortcutInventory::default(),
        inspection_budget,
        &mut work,
    )
    .unwrap();
    assert_eq!(paths, expected);
    let routing_units = 50_000_000 - remaining;

    let mut paths = original.clone();
    let allocation = paths[0].as_ptr();
    let mut stage_budget = routing_units;
    let failure = shortcut_stage(
        obstacles,
        &mut paths,
        &[false],
        &[],
        ShortcutInventory::default(),
        before_units - 1,
        &mut GuardedScan::new(&mut stage_budget, Cancellation::None),
    );
    assert_eq!(
        failure,
        Err(RouteStageFailure::Inspection(Error::WorkLimit))
    );
    assert_eq!(optional_stage(failure), Err(Error::WorkLimit));
    assert_eq!(paths, original);
    assert_eq!(paths[0].as_ptr(), allocation);

    stage_budget = routing_units;
    shortcut_edge_routes(&nodes, &edges, &mut paths, &[false], &[], &mut stage_budget).unwrap();
    assert_eq!(stage_budget, 0);
    assert_eq!(paths, expected);
}
