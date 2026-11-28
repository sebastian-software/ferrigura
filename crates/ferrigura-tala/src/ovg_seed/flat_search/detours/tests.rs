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
