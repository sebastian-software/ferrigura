// SPDX-License-Identifier: MPL-2.0
// D2 TALA b463ea5, internal/routing/edge_postprocess_test.go.

use super::{ClusterBalance, MAX_REVERSAL_WORK, Range, balance_positioned, balance_routes};
use crate::layout_graph::leaf_clusters::Arrangement;
use crate::{Edge, EdgeGeometry, Graph, Layout, Node, NodeGeometry, Point};

type Coordinates = (f64, f64);

struct Route<'a> {
    source: usize,
    target: usize,
    before: &'a [Coordinates],
    after: &'a [Coordinates],
}

fn route<'a>(
    source: usize,
    target: usize,
    before: &'a [Coordinates],
    after: &'a [Coordinates],
) -> Route<'a> {
    Route {
        source,
        target,
        before,
        after,
    }
}

#[test]
fn cluster_balancing() {
    let nodes = [
        [1349.0, 1232.0, 215.0, 126.0],
        [1376.0, 1421.0, 162.0, 126.0],
        [1387.0, 1610.0, 139.0, 126.0],
        [1000.0, 1275.0, 160.0, 126.0],
        [1000.0, 1421.0, 160.0, 126.0],
        [1000.0, 1567.0, 160.0, 126.0],
    ];
    let paths: [&[[f64; 2]]; 5] = [
        &[[1457.0, 1358.0], [1457.0, 1421.0]],
        &[[1457.0, 1610.0], [1457.0, 1547.0]],
        &[
            [1376.0, 1484.0],
            [1268.0, 1484.0],
            [1268.0, 1338.0],
            [1160.0, 1338.0],
        ],
        &[[1376.0, 1484.0], [1160.0, 1484.0]],
        &[
            [1376.0, 1484.0],
            [1268.0, 1484.0],
            [1268.0, 1630.0],
            [1160.0, 1630.0],
        ],
    ];
    let mut layout = Layout {
        nodes: nodes
            .into_iter()
            .enumerate()
            .map(|(i, [x, y, width, height])| NodeGeometry {
                id: i.to_string(),
                x,
                y,
                width,
                height,
            })
            .collect(),
        edges: paths
            .iter()
            .enumerate()
            .map(|(i, path)| EdgeGeometry {
                id: i.to_string(),
                points: path.iter().map(|&[x, y]| Point { x, y }).collect(),
                label: None,
            })
            .collect(),
    };
    let edges = [
        [None, None],
        [None, None],
        [None, Some(0)],
        [None, Some(0)],
        [None, Some(0)],
    ];
    balance_positioned(
        &mut layout,
        std::iter::repeat_n(false, paths.len()),
        ClusterBalance {
            edge_clusters: &edges,
            arrangements: &[Some(Arrangement::Column)],
        },
        MAX_REVERSAL_WORK,
    )
    .unwrap();
    let [a, _, _, _, _, f] = nodes;
    let distribution: Vec<_> = Range {
        floor: f[0] + f[2],
        ceil: a[0],
    }
    .slots(1)
    .collect();
    assert_eq!(distribution.len(), 1);
    assert_eq!(layout.edges[4].points[1].x, distribution[0]);
    assert_eq!(layout.edges[4].points[2].x, distribution[0]);
}

const VERTICAL_PAIR: [[f64; 4]; 2] = [[0.0, 0.0, 1000.0, 1000.0], [0.0, 2000.0, 1000.0, 1000.0]];

fn check(boxes: &[[f64; 4]], routes: &[Route<'_>]) {
    let ids = (0..boxes.len())
        .map(|index| index.to_string())
        .collect::<Vec<_>>();
    let nodes = boxes
        .iter()
        .zip(&ids)
        .map(|(&[_, _, width, height], id)| Node {
            id: id.clone(),
            parent_id: None,
            direction: None,
            is_group: false,
            shape: "rectangle".into(),
            width,
            height,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        })
        .collect();
    let edges = routes
        .iter()
        .enumerate()
        .map(|(index, route)| Edge {
            id: index.to_string(),
            source: ids[route.source].clone(),
            target: ids[route.target].clone(),
            source_arrow: false,
            target_arrow: false,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        })
        .collect();
    let graph = Graph {
        direction: None,
        nodes,
        edges,
    };
    let placed = boxes
        .iter()
        .zip(&ids)
        .map(|(&[x, y, width, height], id)| NodeGeometry {
            id: id.clone(),
            x,
            y,
            width,
            height,
        })
        .collect::<Vec<_>>();
    let geometry = |coordinates: for<'a> fn(&Route<'a>) -> &'a [Coordinates]| {
        routes
            .iter()
            .enumerate()
            .map(|(index, route)| EdgeGeometry {
                id: index.to_string(),
                points: coordinates(route)
                    .iter()
                    .map(|&(x, y)| Point { x, y })
                    .collect(),
                label: None,
            })
            .collect()
    };
    let mut layout = Layout {
        nodes: placed.clone(),
        edges: geometry(|route| route.before),
    };
    balance_routes(&graph, &mut layout).unwrap();
    assert_eq!(layout.nodes, placed);
    assert_eq!(layout.edges, geometry(|route| route.after));
}

#[test]
fn simple_single() {
    check(
        &VERTICAL_PAIR,
        &[route(
            0,
            1,
            &[(1.0, 1000.0), (1.0, 2000.0)],
            &[(500.0, 1000.0), (500.0, 2000.0)],
        )],
    );
}

#[test]
fn simple_double() {
    check(
        &VERTICAL_PAIR,
        &[
            route(
                0,
                1,
                &[(1.0, 1000.0), (1.0, 2000.0)],
                &[(333.0, 1000.0), (333.0, 2000.0)],
            ),
            route(
                0,
                1,
                &[(3.0, 1000.0), (3.0, 2000.0)],
                &[(666.0, 1000.0), (666.0, 2000.0)],
            ),
        ],
    );
}

#[test]
fn simple_double_opposite_directions() {
    check(
        &VERTICAL_PAIR,
        &[
            route(
                0,
                1,
                &[(1.0, 1000.0), (1.0, 2000.0)],
                &[(333.0, 1000.0), (333.0, 2000.0)],
            ),
            route(
                1,
                0,
                &[(3.0, 2000.0), (3.0, 1000.0)],
                &[(666.0, 2000.0), (666.0, 1000.0)],
            ),
        ],
    );
}

#[test]
fn multiple_nodes() {
    check(
        &[
            [0.0, 0.0, 200.0, 1000.0],
            [500.0, 0.0, 200.0, 1000.0],
            [0.0, 2000.0, 1000.0, 1000.0],
        ],
        &[
            route(
                0,
                2,
                &[(1.0, 1000.0), (1.0, 2000.0)],
                &[(100.0, 1000.0), (100.0, 2000.0)],
            ),
            route(
                1,
                2,
                &[(501.0, 1000.0), (501.0, 2000.0)],
                &[(600.0, 1000.0), (600.0, 2000.0)],
            ),
        ],
    );
}

#[test]
fn single_bendy() {
    check(
        &VERTICAL_PAIR,
        &[route(
            0,
            1,
            &[
                (1.0, 1000.0),
                (1.0, 1300.0),
                (300.0, 1300.0),
                (300.0, 2000.0),
            ],
            &[(500.0, 1000.0), (500.0, 1300.0), (500.0, 2000.0)],
        )],
    );
}

#[test]
fn back_to_back() {
    check(
        &[
            [0.0, 0.0, 1000.0, 1000.0],
            [0.0, 2000.0, 1000.0, 1000.0],
            [2000.0, 0.0, 1000.0, 1000.0],
            [2000.0, 2000.0, 1000.0, 1000.0],
        ],
        &[
            route(
                0,
                1,
                &[
                    (1000.0, 500.0),
                    (1450.0, 500.0),
                    (1450.0, 2400.0),
                    (1000.0, 2400.0),
                ],
                &[
                    (1000.0, 500.0),
                    (1333.0, 500.0),
                    (1333.0, 2500.0),
                    (1000.0, 2500.0),
                ],
            ),
            route(
                2,
                3,
                &[
                    (2000.0, 500.0),
                    (1500.0, 500.0),
                    (1500.0, 2500.0),
                    (2000.0, 2500.0),
                ],
                &[
                    (2000.0, 500.0),
                    (1666.0, 500.0),
                    (1666.0, 2500.0),
                    (2000.0, 2500.0),
                ],
            ),
        ],
    );
}

#[test]
fn multiple_ranges() {
    check(
        &[
            [0.0, 0.0, 1000.0, 1000.0],
            [0.0, 6000.0, 1000.0, 1000.0],
            [0.0, 3000.0, 1000.0, 1000.0],
            [0.0, 10000.0, 1000.0, 1000.0],
            [1000.0, 7500.0, 1000.0, 1000.0],
            [5000.0, 0.0, 1000.0, 10000.0],
        ],
        &[
            route(
                0,
                1,
                &[
                    (1000.0, 500.0),
                    (1600.0, 500.0),
                    (1600.0, 6200.0),
                    (1000.0, 6200.0),
                ],
                &[
                    (1000.0, 500.0),
                    (2250.0, 500.0),
                    (2250.0, 6500.0),
                    (1000.0, 6500.0),
                ],
            ),
            route(
                2,
                3,
                &[
                    (1000.0, 3500.0),
                    (2640.0, 3500.0),
                    (2640.0, 10500.0),
                    (1000.0, 10500.0),
                ],
                &[
                    (1000.0, 3500.0),
                    (3500.0, 3500.0),
                    (3500.0, 10500.0),
                    (1000.0, 10500.0),
                ],
            ),
        ],
    );
}

#[test]
fn shared_routes() {
    check(
        &VERTICAL_PAIR,
        &[
            route(
                0,
                1,
                &[(1.0, 1000.0), (1.0, 2000.0)],
                &[(333.0, 1000.0), (333.0, 2000.0)],
            ),
            route(
                0,
                1,
                &[(1.0, 1000.0), (1.0, 2000.0)],
                &[(333.0, 1000.0), (333.0, 2000.0)],
            ),
            route(
                1,
                0,
                &[(3.0, 2000.0), (3.0, 1000.0)],
                &[(666.0, 2000.0), (666.0, 1000.0)],
            ),
        ],
    );
}

#[test]
fn shared_routes_different_ranges() {
    check(
        &[
            [4000.0, 0.0, 3000.0, 1000.0],
            [4500.0, 4000.0, 1000.0, 1000.0],
            [0.0, 2000.0, 1000.0, 1000.0],
        ],
        &[
            route(
                0,
                1,
                &[(4510.0, 1000.0), (4510.0, 4000.0)],
                &[(5000.0, 1000.0), (5000.0, 4000.0)],
            ),
            route(
                0,
                2,
                &[(4510.0, 1000.0), (4510.0, 2500.0), (1000.0, 2500.0)],
                &[(5000.0, 1000.0), (5000.0, 2500.0), (1000.0, 2500.0)],
            ),
        ],
    );
}

#[test]
fn evenly_distributes_only_when_an_integral_step_is_positive() {
    use super::Range;

    let cases: [(f64, f64, i32, &[f64]); 7] = [
        (0.0, 10.0, 1, &[5.0]),
        (0.0, 10.0, 2, &[3.0, 6.0]),
        (0.0, 5.0, 3, &[1.0, 2.0, 3.0]),
        (20.0, 40.0, 5, &[23.0, 26.0, 29.0, 32.0, 35.0]),
        (0.0, 10.0, 0, &[]),
        (0.0, 10.0, -1, &[]),
        (-235.0, -234.0, 1, &[]),
    ];
    for (floor, ceil, count, expected) in cases {
        assert_eq!(
            Range { floor, ceil }.slots(count).collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn computes_buffered_bounds_and_preserves_unbounded_directions() {
    use super::{Axis, Range, Span};

    type Segment = [Coordinates; 2];
    fn span(axis: Axis, [a, b]: Segment) -> Span {
        let (position, start) = axis.coordinates(point(a));
        let (_, end) = axis.coordinates(point(b));
        Span {
            position,
            start,
            end,
        }
    }
    fn point((x, y): Coordinates) -> Point {
        Point { x, y }
    }
    fn check(axis: Axis, moving: Segment, locked: &[Segment], expected: [f64; 2]) {
        let bounds = Range::raw(
            span(axis, moving),
            locked.iter().map(|&segment| span(axis, segment)),
            2.0,
        );
        assert_eq!([bounds.floor, bounds.ceil], expected);
    }
    const MOVING: Segment = [(10.0, 0.0), (10.0, 10.0)];
    const LOWER: Segment = [(0.0, 0.0), (0.0, 10.0)];
    const UPPER: Segment = [(20.0, 0.0), (20.0, 10.0)];
    const SECOND_UPPER: Segment = [(21.0, 0.0), (21.0, 10.0)];

    check(Axis::X, MOVING, &[LOWER, UPPER], [0.0, 20.0]);
    check(
        Axis::Y,
        [(0.0, 10.0), (10.0, 10.0)],
        &[[(0.0, 0.0), (10.0, 0.0)], [(0.0, 20.0), (10.0, 20.0)]],
        [0.0, 20.0],
    );
    check(
        Axis::X,
        MOVING,
        &[
            LOWER,
            UPPER,
            [(8.0, 100.0), (8.0, 110.0)],
            [(18.0, -100.0), (18.0, -110.0)],
            [(15.0, -2.0), (15.0, -12.0)],
        ],
        [0.0, 20.0],
    );
    check(
        Axis::X,
        MOVING,
        &[SECOND_UPPER, UPPER],
        [f64::NEG_INFINITY, 20.0],
    );
    check(
        Axis::X,
        [(10.0, 0.0); 2],
        &[SECOND_UPPER, UPPER],
        [f64::NEG_INFINITY, f64::INFINITY],
    );
}

#[test]
fn balance_bounds_reuse_only_the_unchanged_lock_prefix() {
    use super::{BalanceBounds, Span};

    let vertical = |position| Span {
        position,
        start: 20.0,
        end: 80.0,
    };
    let mut moving = vertical(10.0);
    let mut locked = vec![vertical(0.0), vertical(30.0)];
    let mut bounds = BalanceBounds::default();
    let mut work = 100;
    let mut check = |moving, locked: &[Span], known, expected, charged| {
        let before = work;
        let range = bounds.update(moving, locked, known, &mut work).unwrap();
        assert_eq!([range.floor, range.ceil], expected);
        assert_eq!(before - work, charged);
    };
    check(moving, &locked, 0, [0.0, 30.0], 2);
    locked.push(vertical(15.0));
    check(moving, &locked, 2, [0.0, 15.0], 1);
    moving.position = 20.0;
    check(moving, &locked, 3, [15.0, 30.0], 3);
}

fn vertical_route(x: f64, start: f64, end: f64) -> EdgeGeometry {
    EdgeGeometry {
        id: String::new(),
        points: vec![Point { x, y: start }, Point { x, y: end }],
        label: None,
    }
}

fn rail(edge: usize) -> super::Rail {
    super::Rail { edge, segment: 0 }
}

#[test]
fn balance_order_checks_closed_intervals_and_every_shared_member() {
    use super::{Axis, BalanceOrder, check_balance_order};
    use crate::Error;

    for (start, end, target, expected) in [
        (5.0, 15.0, 30.0, false),
        (10.0, 20.0, 30.0, false),
        (11.0, 20.0, 30.0, true),
        (5.0, 15.0, 19.0, true),
        (5.0, 15.0, 20.0, false),
    ] {
        let edges = [
            vertical_route(10.0, 0.0, 10.0),
            vertical_route(20.0, start, end),
        ];
        let mut work = 100;
        let got = check_balance_order(
            &edges,
            Axis::X,
            [rail(0), rail(1)].into_iter(),
            &[rail(0)],
            &[target],
            &mut work,
        )
        .unwrap();
        assert_eq!(got == BalanceOrder::Preserved, expected);
    }
    let edges = [
        vertical_route(10.0, 0.0, 10.0),
        vertical_route(10.0, 5.0, 30.0),
        vertical_route(20.0, 20.0, 40.0),
    ];
    let batch = [rail(0), rail(1)];
    let proposals = [30.0, 30.0];
    assert_ne!(
        check_balance_order(
            &edges,
            Axis::X,
            (0..3).map(rail),
            &batch,
            &proposals,
            &mut 100
        )
        .unwrap(),
        BalanceOrder::Preserved
    );
    assert_eq!(edges[0].points[0].x, 10.0);
    assert_eq!(edges[1].points[0].x, 10.0);
    assert_eq!(
        check_balance_order(
            &edges,
            Axis::X,
            std::iter::once(rail(2)),
            &batch,
            &proposals,
            &mut 1,
        ),
        Err(Error::WorkLimit)
    );
    assert_eq!(edges[0].points[0].x, 10.0);
    assert_eq!(edges[1].points[0].x, 10.0);
}

#[test]
fn balance_order_continues_after_a_reversal_to_detect_later_contact() {
    use super::{Axis, BalanceOrder, check_balance_order};

    let edges = [10.0, 20.0, 30.0].map(|x| vertical_route(x, 0.0, 10.0));
    let actual = check_balance_order(
        &edges,
        Axis::X,
        [rail(1), rail(2)].into_iter(),
        &[rail(0)],
        &[30.0],
        &mut 100,
    )
    .unwrap();
    assert_eq!(actual, BalanceOrder::ContactChanged);
}
