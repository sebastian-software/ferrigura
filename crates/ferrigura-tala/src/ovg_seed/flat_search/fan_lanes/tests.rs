use super::*;
use crate::layout_graph::Appearance;

fn node(x: f64, y: f64, width: f64, height: f64) -> NodeGeometry {
    NodeGeometry {
        id: String::new(),
        x,
        y,
        width,
        height,
    }
}

fn points(coordinates: [[f64; 2]; 4]) -> Vec<Point> {
    coordinates.map(|[x, y]| Point { x, y }).to_vec()
}

const FAN: [[[f64; 2]; 4]; 3] = [
    [[200.0, 50.0], [200.0, 105.0], [80.0, 105.0], [80.0, 180.0]],
    [
        [260.0, 50.0],
        [260.0, 115.0],
        [128.0, 115.0],
        [128.0, 180.0],
    ],
    [
        [320.0, 50.0],
        [320.0, 125.0],
        [152.0, 125.0],
        [152.0, 180.0],
    ],
];
const PARALLEL: [[[f64; 2]; 4]; 3] = [
    [[184.0, 50.0], [184.0, 105.0], [64.0, 105.0], [64.0, 180.0]],
    [
        [200.0, 50.0],
        [200.0, 115.0],
        [128.0, 115.0],
        [128.0, 180.0],
    ],
    [
        [216.0, 50.0],
        [216.0, 125.0],
        [152.0, 125.0],
        [152.0, 180.0],
    ],
];

fn sample(parallel: bool) -> (Vec<NodeGeometry>, Vec<OrdinaryEdge>, Vec<Vec<Point>>) {
    let mut nodes = vec![node(0.0, 180.0, 160.0, 50.0)];
    let mut edges = Vec::new();
    let mut paths = Vec::new();
    for (index, x) in [200.0, 260.0, 320.0].into_iter().enumerate() {
        let (owner, x) = if index == 0 || !parallel {
            nodes.push(node(x - 30.0, 0.0, 60.0, 50.0));
            (index + 1, x)
        } else {
            (1, 200.0)
        };
        edges.push(OrdinaryEdge {
            owners: [owner, 0],
            arrowheads: ["none".to_owned(), "triangle".to_owned()],
            appearance: Appearance::default(),
            invisible: false,
        });
        paths.push(points([
            [x, 50.0],
            [x, 115.0],
            [80.0, 115.0],
            [80.0, 180.0],
        ]));
    }
    (nodes, edges, paths)
}

#[test]
fn matches_the_pinned_go_fan_and_transposed_fan_lanes() {
    for rotate in [false, true] {
        let (mut nodes, edges, mut paths) = sample(false);
        let mut expected = FAN.map(points);
        if rotate {
            for node in &mut nodes {
                std::mem::swap(&mut node.x, &mut node.y);
                std::mem::swap(&mut node.width, &mut node.height);
            }
            for point in paths.iter_mut().chain(&mut expected).flatten() {
                std::mem::swap(&mut point.x, &mut point.y);
            }
        }
        let mut work = usize::MAX;
        refine_ordinary_fan_lanes(
            &nodes,
            &edges,
            &mut paths,
            &[false; 3],
            &[],
            &[0, 1, 2],
            &mut work,
        )
        .unwrap();
        assert_eq!(paths, expected);
    }
}

#[test]
fn matches_the_pinned_go_parallel_fan_and_preserves_clearance_at_the_caption() {
    let (nodes, edges, before) = sample(true);
    let text = [Rectangle {
        x: 74.0,
        y: 163.0,
        width: 12.0,
        height: 12.0,
    }];
    let mut work = usize::MAX;
    let mut paths = before.clone();
    refine_ordinary_fan_lanes(
        &nodes,
        &edges,
        &mut paths,
        &[false; 3],
        &text,
        &[0, 1, 2],
        &mut work,
    )
    .unwrap();
    assert_eq!(paths, PARALLEL.map(points));

    let mut work = usize::MAX - work - 1;
    let mut paths = before.clone();
    refine_ordinary_fan_lanes(
        &nodes,
        &edges,
        &mut paths,
        &[false; 3],
        &text,
        &[0, 1, 2],
        &mut work,
    )
    .unwrap();
    assert_eq!(paths, before);
}

#[test]
fn leaves_blocked_unselected_and_bidirectional_arrivals_unchanged() {
    let (mut nodes, mut edges, before) = sample(false);
    let mut paths = before.clone();
    let mut work = usize::MAX;

    refine_ordinary_fan_lanes(
        &nodes,
        &edges,
        &mut paths,
        &[false; 3],
        &[],
        &[0],
        &mut work,
    )
    .unwrap();
    assert_eq!(paths, before);

    nodes.push(node(0.0, 105.0, 350.0, 20.0));
    refine_ordinary_fan_lanes(
        &nodes,
        &edges,
        &mut paths,
        &[false; 3],
        &[],
        &[0, 1, 2],
        &mut work,
    )
    .unwrap();
    assert_eq!(paths, before);
    nodes.pop();

    for edge in &mut edges {
        edge.arrowheads[0] = String::from("triangle");
    }
    refine_ordinary_fan_lanes(
        &nodes,
        &edges,
        &mut paths,
        &[false; 3],
        &[],
        &[0, 1, 2],
        &mut work,
    )
    .unwrap();
    assert_eq!(paths, before);
}
