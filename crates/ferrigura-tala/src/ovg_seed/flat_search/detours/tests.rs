use super::*;
use crate::ovg_seed::flat_search::Appearance;

fn point([x, y]: [f64; 2]) -> Point {
    Point { x, y }
}

fn drawing() -> (Vec<NodeGeometry>, [OrdinaryEdge; 3], [Vec<Point>; 3]) {
    let nodes = [
        [0.0, 0.0, 30.0, 60.0],
        [400.0, 120.0, 30.0, 60.0],
        [80.0, 60.0, 20.0, 20.0],
        [300.0, 60.0, 20.0, 20.0],
        [80.0, 100.0, 20.0, 20.0],
        [300.0, 100.0, 20.0, 20.0],
    ]
    .into_iter()
    .map(|[x, y, width, height]| NodeGeometry {
        id: String::new(),
        x,
        y,
        width,
        height,
    })
    .collect();
    let edges = [[0, 1], [2, 3], [4, 5]].map(|owners| OrdinaryEdge {
        owners,
        arrowheads: Default::default(),
        appearance: Appearance::default(),
        invisible: false,
    });
    let routes = [
        [[30.0, 30.0], [200.0, 30.0], [200.0, 150.0], [400.0, 150.0]]
            .map(point)
            .to_vec(),
        [[100.0, 70.0], [300.0, 70.0]].map(point).to_vec(),
        [[100.0, 110.0], [300.0, 110.0]].map(point).to_vec(),
    ];
    (nodes, edges, routes)
}

#[test]
fn detour_matches_go_on_two_independent_painted_crossings() {
    let (nodes, edges, original) = drawing();
    let mut paths = original.clone();
    let mut work = usize::MAX;
    refine_ordinary_detours(&nodes, &edges, &mut paths, &[false; 3], &[], &mut work).unwrap();
    assert_eq!(
        paths[0],
        [[0.0, 45.0], [-20.0, 45.0], [-20.0, 135.0], [400.0, 135.0]].map(point)
    );
    assert_eq!(paths[1..], original[1..]);
    let mut paths = original.clone();
    let mut work = usize::MAX - work - 1;
    refine_ordinary_detours(&nodes, &edges, &mut paths, &[false; 3], &[], &mut work).unwrap();
    assert_eq!(paths, original);
}

#[test]
fn detour_keeps_a_single_crossing_and_an_authored_caption() {
    let (nodes, edges, original) = drawing();
    let mut paths = original.clone();
    let mut work = usize::MAX;
    refine_ordinary_detours(
        &nodes,
        &edges[..2],
        &mut paths[..2],
        &[false; 2],
        &[],
        &mut work,
    )
    .unwrap();
    assert_eq!(paths, original);
    refine_ordinary_detours(
        &nodes,
        &edges,
        &mut paths,
        &[true, false, false],
        &[],
        &mut work,
    )
    .unwrap();
    assert_eq!(paths, original);
}

#[test]
fn detour_requires_crossings_on_painted_straight_portions() {
    let bent = [[0.0, 0.0], [60.0, 0.0], [60.0, 60.0]].map(point);
    let corner = [[58.0, -50.0], [58.0, 2.0], [120.0, 2.0]].map(point);
    let across = [[30.0, -40.0], [30.0, 40.0]].map(point);
    assert!(!cross_on_straight_runs(&bent, &corner));
    assert!(cross_on_straight_runs(&bent, &across));
}

fn boundary_drawing(
    enclosing_wall: bool,
    blocker: Option<[f64; 4]>,
    marker: bool,
) -> (Vec<NodeGeometry>, Vec<DetourNode>, OrdinaryEdge, Vec<Point>) {
    let mut bodies = Vec::new();
    let mut policy = Vec::new();
    let mut add = |[x, y, width, height]: [f64; 4], parent, container| {
        let index = bodies.len();
        bodies.push(NodeGeometry {
            id: index.to_string(),
            x,
            y,
            width,
            height,
        });
        policy.push(DetourNode {
            parent,
            container,
            rectangular: true,
            visible: true,
            ranked: false,
        });
        index
    };
    let outer = enclosing_wall.then(|| add([-20.0, -20.0, 240.0, 540.0], None, true));
    let parent = add([0.0, 0.0, 200.0, 500.0], outer, true);
    let first = add([65.0, 400.0, 72.0, 66.0], Some(parent), false);
    let last = add([65.0, 65.0, 72.0, 66.0], Some(parent), false);
    if let Some(body) = blocker {
        add(body, Some(parent), false);
    }
    let edge = OrdinaryEdge {
        owners: [first, last],
        arrowheads: [
            String::new(),
            if marker {
                "triangle".into()
            } else {
                String::new()
            },
        ],
        appearance: Appearance::default(),
        invisible: false,
    };
    let path = [[65.0, 433.0], [-40.0, 433.0], [-40.0, 98.0], [65.0, 98.0]]
        .map(point)
        .to_vec();
    (bodies, policy, edge, path)
}

#[test]
fn stays_outside_the_container_when_a_child_blocks_the_interior() {
    let (bodies, policy, edge, route) =
        boundary_drawing(false, Some([0.0, 200.0, 200.0, 66.0]), false);
    let mut paths = [route.clone()];
    let original_points = paths[0].as_ptr();
    let policy = DetourPolicy {
        nodes: &policy,
        fixed_edges: &[false],
    };
    let mut work = usize::MAX;
    refine_ordinary_detours_with_policy(
        &bodies,
        &[edge],
        &mut paths,
        &[false],
        &[],
        policy,
        &mut work,
    )
    .unwrap();
    assert_eq!(paths, [route]);
    assert_eq!(paths[0].as_ptr(), original_points);
}

#[test]
fn matches_pinned_go_nested_wall_detours_and_preserves_blocked_routes() {
    let cases = [
        (false, None, false, 33.0),
        (false, Some([0.0, 200.0, 200.0, 66.0]), false, -40.0),
        (true, None, false, 23.0),
        (true, None, true, 23.0),
        (false, Some([30.0, 200.0, 20.0, 66.0]), false, 15.0),
    ];
    for (outer, blocker, marker, lane) in cases {
        let (bodies, metadata, edge, route) = boundary_drawing(outer, blocker, marker);
        let mut paths = [route.clone()];
        let edges = [edge];
        let policy = DetourPolicy {
            nodes: &metadata,
            fixed_edges: &[false],
        };
        let mut work = usize::MAX;
        refine_ordinary_detours_with_policy(
            &bodies,
            &edges,
            &mut paths,
            &[false],
            &[],
            policy,
            &mut work,
        )
        .unwrap();
        assert_eq!(
            paths[0],
            [[65.0, 433.0], [lane, 433.0], [lane, 98.0], [65.0, 98.0]].map(point)
        );
        let mut paths = [route.clone()];
        let mut less = usize::MAX - work - 1;
        refine_ordinary_detours_with_policy(
            &bodies,
            &edges,
            &mut paths,
            &[false],
            &[],
            policy,
            &mut less,
        )
        .unwrap();
        assert_eq!(paths, [route]);
    }
}
