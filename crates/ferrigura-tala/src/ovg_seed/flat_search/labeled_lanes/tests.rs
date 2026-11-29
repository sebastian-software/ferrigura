use super::super::shortcut::length;
use super::*;
use crate::layout_graph::Appearance;
use crate::route_output::{Anchor, LAYOUT_STROKE_WIDTH, RoutedLabel};

fn points(coordinates: &[[f64; 2]]) -> Vec<Point> {
    coordinates.iter().map(|&[x, y]| Point { x, y }).collect()
}

fn nodes() -> [NodeGeometry; 2] {
    [0.0, 300.0].map(|y| NodeGeometry {
        id: String::new(),
        x: 0.0,
        y,
        width: 200.0,
        height: 80.0,
    })
}

fn edges(reciprocal: bool) -> [OrdinaryEdge; 2] {
    [[0, 1], if reciprocal { [1, 0] } else { [0, 1] }].map(|owners| OrdinaryEdge {
        owners,
        arrowheads: ["none".to_owned(), "triangle".to_owned()],
        appearance: Appearance::default(),
        invisible: false,
    })
}

fn labels(index: usize, path: &[Point], _: &mut usize) -> Result<SelectedRouteText, Error> {
    let width = [70.0, 76.0][index];
    let position = RoutedLabel {
        anchor: Anchor::OutsideTopCenter,
        percentage: 0.0,
        width,
        height: 18.0,
    };
    let top_left = position.top_left(path, LAYOUT_STROKE_WIDTH).unwrap();
    Ok(SelectedRouteText {
        main: Some(Rectangle {
            x: top_left.x - 2.0,
            y: top_left.y,
            width: width + 4.0,
            height: 18.0,
        }),
        endpoints: [None; 2],
    })
}

#[test]
fn matches_pinned_go_straight_parallel_and_reciprocal_label_lanes() {
    for reciprocal in [false, true] {
        let nodes = nodes();
        let edges = edges(reciprocal);
        let authored = [SelectedRouteLabels {
            main: true,
            endpoints: [false; 2],
        }; 2];
        let first = points(&[[80.0, 80.0], [80.0, 300.0]]);
        let mut other = points(&[[120.0, 80.0], [120.0, 300.0]]);
        if reciprocal {
            other.reverse();
        }
        let input = [first, other];
        let mut paths = input.clone();
        let mut work = usize::MAX;
        refine_labeled_lanes(
            &nodes, &edges, &mut paths, &[None; 2], &authored, labels, &mut work,
        )
        .unwrap();
        let expected = if reciprocal {
            [
                points(&[[120.0, 80.0], [120.0, 300.0]]),
                points(&[[80.0, 300.0], [80.0, 80.0]]),
            ]
        } else {
            [
                points(&[[39.0, 80.0], [39.0, 300.0]]),
                points(&[[120.0, 80.0], [120.0, 300.0]]),
            ]
        };
        assert_eq!(paths, expected);
        let mut paths = input.clone();
        let mut work = usize::MAX - work - 1;
        refine_labeled_lanes(
            &nodes, &edges, &mut paths, &[None; 2], &authored, labels, &mut work,
        )
        .unwrap();
        assert_eq!(paths, input);
    }
}

#[test]
fn matches_pinned_go_straightening_a_reciprocal_u_for_a_source_label() {
    let input = [
        points(&[[80.0, 80.0], [80.0, 300.0]]),
        points(&[[200.0, 335.0], [210.0, 335.0], [210.0, 40.0], [200.0, 40.0]]),
    ];
    let authored = [
        SelectedRouteLabels {
            main: true,
            endpoints: [false; 2],
        },
        SelectedRouteLabels {
            main: true,
            endpoints: [true, false],
        },
    ];
    let paint = |index: usize, path: &[Point], work: &mut usize| {
        let mut label = labels(index, path, work)?;
        if index == 1 {
            let vertical = path[0].x == path[1].x;
            let distance = if vertical { 15.0 } else { 42.5 };
            let label_width = 75.0;
            let label_height = 20.0;
            let mark = RoutedLabel {
                anchor: Anchor::UnlockedTop,
                percentage: distance / length(path),
                width: label_width,
                height: label_height,
            };
            let point = mark.top_left(path, 2.0).unwrap();
            label.endpoints[0] = Some(Rectangle {
                x: point.x,
                y: point.y,
                width: label_width,
                height: label_height,
            });
        }
        Ok(label)
    };
    let mut paths = input.clone();
    let mut work = usize::MAX;
    refine_labeled_lanes(
        &nodes(),
        &edges(true),
        &mut paths,
        &[None; 2],
        &authored,
        paint,
        &mut work,
    )
    .unwrap();
    assert_eq!(paths[0], input[0]);
    assert_eq!(paths[1], points(&[[8.0, 300.0], [8.0, 80.0]]));
}

#[test]
fn leaves_labeled_bundles_with_outside_node_text_alone() {
    let mut paths = [
        points(&[[80.0, 80.0], [80.0, 300.0]]),
        points(&[[120.0, 80.0], [120.0, 300.0]]),
    ];
    let input = paths.clone();
    let outside = SelectedNodeText {
        area: Rectangle {
            x: 30.0,
            y: 85.0,
            width: 70.0,
            height: 18.0,
        },
        outside: true,
    };
    let mut work = usize::MAX;
    let authored = [SelectedRouteLabels {
        main: true,
        endpoints: [false; 2],
    }; 2];
    refine_labeled_lanes(
        &nodes(),
        &edges(false),
        &mut paths,
        &[Some(outside), None],
        &authored,
        labels,
        &mut work,
    )
    .unwrap();
    assert_eq!(paths, input);
}
