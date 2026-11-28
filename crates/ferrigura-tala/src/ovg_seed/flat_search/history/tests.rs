use super::*;
use crate::ovg_seed::Vertex;

fn graph(points: &[[f64; 2]]) -> LinkedVisibility {
    LinkedVisibility {
        vertices: points
            .iter()
            .map(|&[x, y]| Vertex {
                point: Point { x, y },
                owners: Vec::new(),
            })
            .collect(),
        ports_by_node: Vec::new(),
        centers_by_node: vec![0, points.len() - 1],
        links: Vec::new(),
        tunnel_link_count: 0,
        near_port_owners: vec![Vec::new(); points.len()],
    }
}

fn edge() -> OrdinaryEdge {
    OrdinaryEdge {
        owners: [0, 1],
        arrowheads: [String::new(), String::from("triangle")],
        appearance: Appearance::default(),
        invisible: false,
    }
}

#[test]
fn nondirected_edges_share_only_one_cluster_siblings_with_matching_appearance() {
    use crate::layout_graph::leaf_clusters::Arrangement;
    use crate::ovg_seed::flat_search::cluster_search::RoutingCluster;

    let clusters = ClusterLookup::new(
        9,
        [vec![0, 2, 3], vec![1, 4, 5]]
            .into_iter()
            .map(|members| RoutingCluster {
                members,
                arrangement: Arrangement::Row,
                desired: Arrangement::Row,
            })
            .collect(),
    )
    .unwrap();
    let candidate = edge();
    let case = |arrowheads: [&str; 2]| {
        let make = |owners| OrdinaryEdge {
            owners,
            arrowheads: arrowheads.map(String::from),
            ..candidate.clone()
        };
        let candidate = make([0, 1]);
        let shares = |others: &[OrdinaryEdge]| {
            let mut work = usize::MAX;
            can_share(&candidate, others.iter(), &clusters, &mut work).unwrap()
        };
        assert!(shares(&[make([2, 6]), make([7, 3])]));
        assert!(shares(&[make([4, 6]), make([7, 5])]));
        assert!(!shares(&[make([2, 6]), make([7, 4])]));
        assert!(!shares(&[make([2, 6]), make([0, 7])]));
        assert!(shares(&[make([0, 6]), make([0, 7])]));

        let mut changed = make([7, 3]);
        changed.appearance.opacity = Some(String::from("0.5"));
        assert!(!shares(&[make([2, 6]), changed]));
        let mut directed = make([7, 3]);
        directed.arrowheads = [String::new(), String::from("triangle")];
        assert!(!shares(&[make([2, 6]), directed]));
    };
    case(["triangle", "triangle"]);
    case(["", ""]);
    let others = [OrdinaryEdge {
        owners: [2, 6],
        ..candidate.clone()
    }];
    let mut work = usize::MAX;
    assert!(!can_share(&candidate, others.iter(), &clusters, &mut work).unwrap());
}

fn route(vertices: &[usize]) -> SearchRoute {
    SearchRoute {
        vertices: vertices.to_vec(),
        cost: 0.0,
    }
}

#[test]
fn route_opposing_colinear() {
    let graph = graph(&[[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [200.0, 100.0]]);
    let mut route = AcceptedRoute {
        edge: edge(),
        vertices: vec![0, 1, 2, 3],
        directions: None,
    };
    let cases = [
        ([0.0, 0.0], [100.0, 0.0], [false, true]),
        ([100.0, 0.0], [100.0, 100.0], [false, true]),
        ([190.0, 0.0], [100.0, 0.0], [false, false]),
        ([90.0, 0.0], [120.0, 0.0], [false, true]),
        ([101.0, 0.0], [200.0, 0.0], [false, false]),
        ([0.0, 0.0], [100.0, 100.0], [false, false]),
        ([120.0, 100.0], [300.0, 100.0], [false, false]),
    ];
    let mut work = usize::MAX;
    for ([x1, y1], [x2, y2], expected) in cases {
        let a = Point { x: x1, y: y1 };
        let b = Point { x: x2, y: y2 };
        for ((from, to), expected) in [(a, b), (b, a)].into_iter().zip(expected) {
            assert_eq!(
                route.opposes(&graph, &[], Segment { from, to }, &mut work),
                Ok(expected)
            );
        }
    }
}

#[test]
fn add_route_preserves_order_at_points_and_deduplicates_indexed_segments() {
    let graph = graph(&[
        [5.0, 5.0],
        [5.0, 10.0],
        [15.0, 10.0],
        [15.0, 15.0],
        [20.0, 15.0],
    ]);
    let mut work = usize::MAX;
    let mut history = RouteHistory::new(&graph, &mut work).unwrap();
    assert_eq!(
        history.accept(edge(), route(&[0, 1, 2, 3, 4]), &mut 11),
        Err(Error::WorkLimit)
    );
    assert!(history.routes.is_empty());
    assert!(history.segments.is_empty());
    assert!(history.points.is_empty());
    assert_eq!(
        history.accept(edge(), route(&[0, 1, 1, 4]), &mut work),
        Err(Error::InvalidGraph)
    );
    for _ in 0..2 {
        history
            .accept(edge(), route(&[0, 1, 2, 3, 4]), &mut work)
            .unwrap();
    }
    assert_eq!(history.routes.len(), 2);
    assert_eq!(history.segments, [[1, 2], [2, 3]].into_iter().collect());
    assert_eq!(history.lines.len(), 2);
    assert_eq!(
        history
            .lines
            .each_ref()
            .map(|lines| lines[0].segments.len()),
        [1, 1]
    );
    for index in 0..5 {
        assert_eq!(history.routes_at(index), &[0, 1]);
    }
}

#[test]
fn rejects_duplicate_ovg_identity_inside_an_ordinary_route() {
    let mut graph = graph(&[[5.0, 5.0], [10.0, 5.0], [20.0, 5.0]]);
    graph.centers_by_node = vec![0, 2];
    let mut work = usize::MAX;
    let mut history = RouteHistory::new(&graph, &mut work).unwrap();
    assert_eq!(
        history.accept(edge(), route(&[0, 1, 1, 2]), &mut work),
        Err(Error::InvalidGraph)
    );
    assert!(history.routes.is_empty());
}

#[test]
fn accepts_the_same_loop_center_at_both_ends() {
    let mut graph = graph(&[[5.0, 5.0], [10.0, 5.0]]);
    graph.centers_by_node = vec![0];
    let mut work = usize::MAX;
    let mut history = RouteHistory::new(&graph, &mut work).unwrap();
    let mut edge = edge();
    edge.owners = [0, 0];
    history.accept(edge, route(&[0, 1, 0]), &mut work).unwrap();
    assert_eq!(history.routes_at(0), &[0, 0]);
    assert_eq!(history.routes_at(1), &[0]);
}

const SIX_INDEXED_EDGES: [[[f64; 2]; 2]; 6] = [
    [[5.0, 5.0], [5.0, 15.0]],
    [[5.0, 25.0], [5.0, 39.0]],
    [[7.0, 5.0], [7.0, 15.0]],
    [[5.0, 5.0], [7.0, 5.0]],
    [[20.0, 25.0], [30.0, 25.0]],
    [[0.0, 40.0], [50.0, 40.0]],
];

fn indexed_graph(segments: &[[[f64; 2]; 2]], probes: &[[[f64; 2]; 2]]) -> LinkedVisibility {
    let coordinates: Vec<_> = segments.iter().chain(probes).flatten().copied().collect();
    graph(&coordinates)
}

fn index_edges(graph: &LinkedVisibility, count: usize) -> RouteHistory<'_> {
    let mut work = usize::MAX;
    let mut history = RouteHistory::new(graph, &mut work).unwrap();
    for index in 0..count {
        history.insert_line_segment([2 * index, 2 * index + 1]);
    }
    history
}

#[test]
fn indexes_horizontal_and_vertical_edges_and_ignores_diagonals() {
    let segments = [
        [[5.0, 5.0], [5.0, 15.0]],
        [[5.0, 5.0], [15.0, 5.0]],
        [[5.0, 10.0], [15.0, 5.0]],
    ];
    let graph = indexed_graph(&segments, &[]);
    let mut work = usize::MAX;
    let mut index = RouteHistory::new(&graph, &mut work).unwrap();
    index.insert_line_segment([0, 1]);
    assert_eq!(index.lines[Direction::Vertical.index()].len(), 1);
    assert!(index.lines[Direction::Horizontal.index()].is_empty());
    assert_eq!(
        index.line(Direction::Vertical, 5.0).unwrap().segments,
        [[0, 1]]
    );
    index.insert_line_segment([2, 3]);
    assert_eq!(index.lines[Direction::Vertical.index()].len(), 1);
    assert_eq!(index.lines[Direction::Horizontal.index()].len(), 1);
    assert_eq!(
        index.line(Direction::Horizontal, 5.0).unwrap().segments,
        [[2, 3]]
    );
    index.insert_line_segment([4, 5]);
    assert_eq!(index.lines[Direction::Vertical.index()].len(), 1);
    assert_eq!(index.lines[Direction::Horizontal.index()].len(), 1);
}

#[test]
fn indexed_crossings_ignore_shared_endpoints_self_and_diagonals() {
    let probes = [
        SIX_INDEXED_EDGES[0],
        SIX_INDEXED_EDGES[5],
        SIX_INDEXED_EDGES[3],
        [[50.0, 40.0], [0.0, 40.0]],
        [[6.0, 4.0], [6.0, 10.0]],
        [[5.0, 19.0], [5.0, 50.0]],
        [[1.0, 9.0], [19.0, 9.0]],
        [[6.0, 0.0], [6.0, 4.0]],
        [[6.0, 39.0], [30.0, 39.0]],
        [[0.0, 0.0], [50.0, 50.0]],
    ];
    let graph = indexed_graph(&SIX_INDEXED_EDGES, &probes);
    let index = index_edges(&graph, SIX_INDEXED_EDGES.len());
    let expected = [
        false, false, false, false, true, true, true, false, false, false,
    ];
    let mut work = usize::MAX;
    for (position, crosses) in expected.into_iter().enumerate() {
        let first = (SIX_INDEXED_EDGES.len() + position) * 2;
        assert_eq!(
            index.has_crossing([first, first + 1], &mut work),
            Ok(crosses)
        );
    }
}

#[test]
fn overlaps_include_touching_collinear_spans_and_exclude_crossings() {
    let probes = [
        SIX_INDEXED_EDGES[3],
        SIX_INDEXED_EDGES[0],
        [[5.0, 14.0], [5.0, 25.0]],
        [[6.0, 0.0], [6.0, 80.0]],
        [[0.0, 0.0], [50.0, 50.0]],
    ];
    let graph = indexed_graph(&SIX_INDEXED_EDGES, &probes);
    let index = index_edges(&graph, SIX_INDEXED_EDGES.len());
    let expected = [
        vec![[6, 7]],
        vec![[0, 1]],
        vec![[0, 1], [2, 3]],
        vec![],
        vec![],
    ];
    let mut work = usize::MAX;
    for (position, overlaps) in expected.into_iter().enumerate() {
        let first = (SIX_INDEXED_EDGES.len() + position) * 2;
        assert_eq!(
            index
                .overlapping_segments(index.segment([first, first + 1]), &mut work)
                .unwrap(),
            overlaps
        );
    }
}

#[test]
fn sparse_crossings_charge_the_exact_logical_scan_in_both_directions() {
    for transpose in [false, true] {
        let rotate = |[x, y]: [f64; 2]| if transpose { [y, x] } else { [x, y] };
        let segments: Vec<_> = (0..512)
            .map(f64::from)
            .map(|x| [[x, 10.0], [x, 20.0]].map(rotate))
            .collect();
        let probes = [[[509.25, 15.0], [510.25, 15.0]].map(rotate)];
        let graph = indexed_graph(&segments, &probes);
        let index = index_edges(&graph, segments.len());
        let pair = [segments.len() * 2, segments.len() * 2 + 1];
        let mut work = 1000;
        assert_eq!(index.has_crossing(pair, &mut work), Ok(true));
        assert_eq!(1000 - work, 512);
        let mut work = 100;
        assert_eq!(index.has_crossing(pair, &mut work), Err(Error::WorkLimit));
        assert_eq!(work, 0);
    }
}

#[test]
fn indexed_crossings_match_the_pinned_go_seeded_brute_force_comparison() {
    let mut random = crate::go_rand::fixture_pcg::GoFixturePcg::new(143, 731);
    let segments: Vec<_> = (0..200)
        .map(|_| {
            let x = random.below(100) - 50.25;
            let y = random.below(100) - 50.25;
            let length = random.below(15) + 1.0;
            if random.below(2) == 0.0 {
                [[x, y], [x + length, y]]
            } else {
                [[x, y], [x, y + length]]
            }
        })
        .collect();
    let probes: Vec<_> = (0..2000)
        .map(|_| {
            let x = random.below(140) - 70.25;
            let y = random.below(140) - 70.25;
            let mut length = random.below(31) - 15.0;
            if length == 0.0 {
                length = 0.5;
            }
            if random.below(2) == 0.0 {
                [[x, y], [x, y + length]]
            } else {
                [[x, y], [x + length, y]]
            }
        })
        .collect();
    let graph = indexed_graph(&segments, &probes);
    let index = index_edges(&graph, segments.len());
    let as_segment = |[[x, y], [a, b]]: [[f64; 2]; 2]| Segment {
        from: Point { x, y },
        to: Point { x: a, y: b },
    };
    let segments: Vec<_> = segments.into_iter().map(as_segment).collect();
    let mut work = usize::MAX;
    for (i, probe) in probes.into_iter().enumerate() {
        let query = as_segment(probe);
        let expected = segments
            .iter()
            .any(|&segment| brute_force_crosses(query, segment));
        let first = (segments.len() + i) * 2;
        assert_eq!(
            index.has_crossing([first, first + 1], &mut work),
            Ok(expected),
            "probe {i}"
        );
    }
}

fn brute_force_crosses(a: Segment, b: Segment) -> bool {
    if a.shares_point(b) {
        return false;
    }
    let a_dir = a.direction().unwrap();
    let b_dir = b.direction().unwrap();
    let (axis, first, last) = a.ordered(a_dir);
    let (other_axis, other_first, other_last) = b.ordered(b_dir);
    if a_dir == b_dir {
        axis == other_axis && first.max(other_first) < last.min(other_last)
    } else {
        first <= other_axis && other_axis <= last && other_first <= axis && axis <= other_last
    }
}
