use serde::Deserialize;

use super::*;
use crate::labeling::shared_obstacles;
use crate::layout_graph::LayoutGraph;
use crate::route_output::Anchor;
use crate::{EdgeGeometry, Graph};

#[test]
fn ordinary_observatory_seed_one_matches_pinned_go() {
    #[derive(Deserialize)]
    struct Fixture {
        graph: Graph,
        before: Before,
        after: Vec<EdgeGeometry>,
    }
    #[derive(Deserialize)]
    struct Before {
        nodes: Vec<Box>,
    }

    let fixture: Fixture =
        serde_json::from_str(include_str!("../../balance/observatory.json")).unwrap();
    let graph = LayoutGraph::translate(&fixture.graph).unwrap();
    let mut node_labels = vec![None; graph.nodes.len()];
    for node in &graph.nodes {
        node_labels[node.input_index] = node.label.as_ref();
    }
    let paths: Vec<_> = fixture.after.into_iter().map(|edge| edge.points).collect();
    let edge_labels: Vec<_> = graph.edges.iter().map(|edge| edge.label.as_ref()).collect();
    let result = place_ordinary(
        &fixture.before.nodes,
        &node_labels,
        &paths,
        &edge_labels,
        &vec![None; paths.len()],
    )
    .unwrap();
    let mut work = LabelWork::new(Cancellation::None, MAX_WORK).unwrap();
    assert_eq!(
        placement_order(&paths, &edge_labels, &vec![None; paths.len()], &mut work).unwrap(),
        [7, 5, 0, 2, 8, 3, 1, 4, 6]
    );
    assert_eq!(
        result.node_boxes[2],
        Some(Box {
            x: 1200.0,
            y: 1268.5,
            width: 0.0,
            height: 0.0
        })
    );
    let expected = [
        (Anchor::OutsideTopCenter, 1467.0, 1137.0, 75.0),
        (Anchor::OutsideTopLeft, 1382.0, 1236.0, 63.0),
        (Anchor::OutsideTopCenter, 1069.0, 1310.0, 61.0),
        (Anchor::OutsideTopRight, 1141.0, 1317.0, 99.0),
        (Anchor::OutsideBottomLeft, 1345.0, 1275.0, 83.0),
        (Anchor::OutsideBottomCenter, 1111.0, 1540.0, 72.0),
        (Anchor::OutsideTopCenter, 1331.0, 1427.0, 64.0),
        (Anchor::OutsideTopCenter, 1228.0, 1040.0, 76.0),
        (Anchor::OutsideTopCenter, 1593.0, 1062.0, 72.0),
    ];
    for (index, (anchor, x, y, width)) in expected.into_iter().enumerate() {
        let label = result.edge_labels[index].unwrap();
        assert_eq!(label.anchor, anchor);
        assert_eq!(label.percentage.to_bits(), 0.0_f64.to_bits());
        assert_eq!(
            result.edge_boxes[index],
            Some(Box {
                x,
                y,
                width,
                height: 21.0
            })
        );
    }
}

#[test]
fn caption_order_prioritizes_bends_and_preserves_caller_order_on_equal_lengths() {
    let path = |coordinates: &[(f64, f64)]| {
        coordinates
            .iter()
            .map(|&(x, y)| Point { x, y })
            .collect::<Vec<_>>()
    };
    let paths = [
        path(&[(0.0, 0.0), (3.0, 4.0)]),
        path(&[(0.0, 0.0), (4.0, 0.0), (4.0, 6.0)]),
        path(&[(0.0, 0.0), (0.0, 5.0)]),
        path(&[(0.0, 0.0), (0.0, 1.0)]),
        path(&[(0.0, 0.0), (0.0, 0.5), (0.5, 0.5)]),
    ];
    let caption = Label {
        text: "caption".into(),
        width: 4.0,
        height: 4.0,
    };
    let labels = [
        Some(&caption),
        Some(&caption),
        Some(&caption),
        None,
        Some(&caption),
    ];
    let mut work = LabelWork::new(Cancellation::None, MAX_WORK).unwrap();
    assert_eq!(
        placement_order(&paths, &labels, &vec![None; paths.len()], &mut work).unwrap(),
        [4, 1, 0, 2]
    );
    let node = Box {
        x: 0.0,
        y: 0.0,
        width: 10.0,
        height: 8.0,
    };
    let result = place_ordinary(
        &[node, node],
        &[None, Some(&caption)],
        &paths,
        &labels,
        &vec![None; paths.len()],
    )
    .unwrap();
    assert_eq!(
        result.node_boxes,
        [
            None,
            Some(Box {
                x: 3.0,
                y: -9.0,
                width: 4.0,
                height: 4.0
            })
        ]
    );
    assert!(result.edge_boxes[3].is_none());
    assert!(result.edge_labels[3].is_none());
}

#[test]
fn parallel_label_repair_keeps_completed_placement_when_budget_runs_out() {
    let shapes = [
        Box {
            x: 0.0,
            y: 0.0,
            width: 160.0,
            height: 160.0,
        },
        Box {
            x: 0.0,
            y: 319.0,
            width: 160.0,
            height: 160.0,
        },
    ];
    let paths = [40.0, 80.0, 120.0].map(|x| vec![Point { x, y: 160.0 }, Point { x, y: 319.0 }]);
    let caption = Label {
        text: "four lines".into(),
        width: 75.0,
        height: 69.0,
    };
    let captions = [Some(&caption); 3];
    let mut placement = Placement {
        paths: &paths,
        edge_labels: &captions,
        previous: None,
        order: vec![0, 1, 2],
        topology: None,
        clusters: None,
        others: shapes
            .into_iter()
            .map(|body| NodeObstacle {
                body,
                is_container: false,
            })
            .collect(),
        shared: vec![],
        obstacles: vec![],
        candidates: vec![],
    };
    let mut work = LabelWork::new(Cancellation::None, MAX_WORK).unwrap();
    let (fixed, collisions) = placement.greedy(&mut work).unwrap();
    assert!(!collisions.is_empty());
    let greedy = placement.candidates.clone();
    let mut repair = LabelWork::new(Cancellation::None, 10).unwrap();
    placement.repair(fixed, collisions, &mut repair).unwrap();
    assert_eq!(placement.candidates, greedy);

    let repaired = place_ordinary(
        &shapes,
        &[None; 2],
        &paths,
        &captions,
        &vec![None; paths.len()],
    )
    .unwrap();
    let expected = [
        (Anchor::OutsideBottomCenter, -42.0, 205.0),
        (Anchor::OutsideTopLeft, 87.0, 165.0),
        (Anchor::OutsideTopRight, 127.0, 245.0),
    ];
    let mut occupied = shapes.to_vec();
    for (index, (anchor, x, y)) in expected.into_iter().enumerate() {
        let label = repaired.edge_labels[index].unwrap();
        assert_eq!(label.anchor, anchor);
        assert_eq!(label.percentage.to_bits(), 0.0_f64.to_bits());
        let body = repaired.edge_boxes[index].unwrap();
        assert_eq!(
            body,
            Box {
                x,
                y,
                width: 75.0,
                height: 69.0
            }
        );
        assert!(occupied.iter().all(|&other| !overlaps(body, other, 0.0)));
        occupied.push(body);
    }
}

#[test]
fn places_outside_node_caption_before_selecting_the_pinned_go_edge_caption() {
    #[derive(serde::Deserialize)]
    struct Fixture {
        bodies: Vec<Box>,
        node_labels: Vec<Option<NodeLabel>>,
        edges: Vec<EdgeLabel>,
    }

    #[derive(serde::Deserialize)]
    struct NodeLabel {
        area: Box,
        outside: bool,
    }

    #[derive(serde::Deserialize)]
    struct EdgeLabel {
        path: Vec<[f64; 2]>,
        size: Option<[f64; 2]>,
    }

    let fixture: Fixture = serde_json::from_str(include_str!("case32.json")).unwrap();
    let label = |width, height| Label {
        text: String::new(),
        width,
        height,
    };
    let nodes: Vec<_> = fixture
        .node_labels
        .iter()
        .map(|caption| {
            caption
                .as_ref()
                .map(|caption| label(caption.area.width, caption.area.height))
        })
        .collect();
    let edges: Vec<_> = fixture
        .edges
        .iter()
        .map(|edge| edge.size.map(|[width, height]| label(width, height)))
        .collect();
    let paths: Vec<_> = fixture
        .edges
        .iter()
        .map(|edge| edge.path.iter().map(|&[x, y]| Point { x, y }).collect())
        .collect();
    let placed = place_ordinary(
        &fixture.bodies,
        &nodes.iter().map(Option::as_ref).collect::<Vec<_>>(),
        &paths,
        &edges.iter().map(Option::as_ref).collect::<Vec<_>>(),
        &vec![None; edges.len()],
    )
    .unwrap();
    assert_eq!(
        placed.node_boxes,
        fixture
            .node_labels
            .iter()
            .map(|caption| caption.as_ref().map(|label| label.area))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        placed.node_label_outside,
        fixture
            .node_labels
            .iter()
            .map(|caption| caption.as_ref().is_some_and(|label| label.outside))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        placed.edge_boxes[10],
        Some(Box {
            x: 194.0,
            y: 546.0,
            width: 84.0,
            height: 18.0
        })
    );
}

#[test]
fn shared_routes_leave_exclusive_gaps_between_occupied_intervals() {
    for vertical in [false, true] {
        for reverse in [false, true] {
            let routes: Vec<Vec<Point>> = [[0.0, 100.0], [10.0, 20.0], [30.0, 40.0], [50.0, 50.0]]
                .into_iter()
                .map(|range| {
                    let mut path = range.map(|position| {
                        if vertical {
                            Point {
                                x: 0.0,
                                y: position,
                            }
                        } else {
                            Point {
                                x: position,
                                y: 0.0,
                            }
                        }
                    });
                    if reverse {
                        path.reverse();
                    }
                    path.to_vec()
                })
                .collect();
            let result = shared_obstacles(&routes).unwrap();
            let expected = [10.0, 30.0].map(|start| {
                if vertical {
                    Box {
                        x: -12.5,
                        y: start,
                        width: 25.0,
                        height: 10.0,
                    }
                } else {
                    Box {
                        x: start,
                        y: -12.5,
                        width: 10.0,
                        height: 25.0,
                    }
                }
            });
            assert_eq!(result, expected);
        }
    }
}

#[test]
fn shared_route_intervals_match_all_three_pinned_go_overlaps() {
    let path =
        |coordinates: &[[f64; 2]]| coordinates.iter().map(|&[x, y]| Point { x, y }).collect();
    let routes = [
        path(&[
            [300.0, 300.0],
            [200.0, 300.0],
            [200.0, 200.0],
            [100.0, 200.0],
        ]),
        path(&[
            [300.0, 350.0],
            [200.0, 350.0],
            [200.0, 100.0],
            [300.0, 100.0],
        ]),
        path(&[[300.0, 100.0], [50.0, 100.0], [50.0, 150.0]]),
        path(&[
            [300.0, 100.0],
            [200.0, 100.0],
            [200.0, 180.0],
            [100.0, 180.0],
        ]),
    ];
    assert_eq!(
        shared_obstacles(&routes).unwrap(),
        [
            Box {
                x: 187.5,
                y: 100.0,
                width: 25.0,
                height: 80.0
            },
            Box {
                x: 187.5,
                y: 200.0,
                width: 25.0,
                height: 100.0
            },
            Box {
                x: 200.0,
                y: 87.5,
                width: 100.0,
                height: 25.0
            },
        ],
    );
}

#[test]
fn fixed_edge_labels_keep_position_and_reserve_space_for_other_labels() {
    use crate::route_output::Anchor;

    let nodes = [0.0, 300.0].map(|x| Box {
        x,
        y: 0.0,
        width: 40.0,
        height: 40.0,
    });
    let path = vec![Point { x: 40.0, y: 20.0 }, Point { x: 300.0, y: 20.0 }];
    let paths = [path.clone(), path];
    let caption = Label {
        text: "the label".to_owned(),
        width: 80.0,
        height: 20.0,
    };
    for anchor in [Anchor::InsideMiddleCenter, Anchor::OutsideTopCenter] {
        let fixed = RoutedLabel {
            anchor,
            percentage: 0.25,
            width: 80.0,
            height: 20.0,
        };
        let result = place_ordinary(
            &nodes,
            &[None; 2],
            &paths,
            &[Some(&caption); 2],
            &[Some(fixed), None],
        )
        .unwrap();
        let retained = result.edge_labels[0].unwrap();
        assert_eq!(retained.anchor, anchor);
        assert_eq!(retained.percentage, 0.25);
        assert!(!overlaps(
            result.edge_boxes[0].unwrap(),
            result.edge_boxes[1].unwrap(),
            0.0
        ));
    }
}

struct AtomicPlacement {
    nodes: [Box; 32],
    paths: [Vec<Point>; 2],
    node_label: Label,
    edge_labels: [Label; 2],
    fixed: [Option<RoutedLabel>; 2],
}

impl AtomicPlacement {
    fn new() -> Self {
        Self {
            nodes: std::array::from_fn(|index| Box {
                x: f64::from((index % 8) as u32) * 300.0,
                y: f64::from((index / 8) as u32) * 300.0,
                width: 40.0,
                height: 40.0,
            }),
            paths: [20.0, 320.0].map(|y| vec![Point { x: 40.0, y }, Point { x: 300.0, y }]),
            node_label: Label {
                text: "node label".into(),
                width: 50.0,
                height: 20.0,
            },
            edge_labels: ["first", "second"].map(|text| Label {
                text: text.into(),
                width: 40.0,
                height: 20.0,
            }),
            fixed: [
                Some(RoutedLabel {
                    anchor: Anchor::UnlockedBottom,
                    percentage: 0.45,
                    width: 40.0,
                    height: 20.0,
                }),
                None,
            ],
        }
    }

    fn run(&self, work: &mut LabelWork<'_>) -> Result<OrdinaryLabels, Error> {
        let mut node_labels = [None; 32];
        node_labels[0] = Some(&self.node_label);
        place(
            Geometry {
                nodes: &self.nodes,
                paths: &self.paths,
                shapes: None,
            },
            &node_labels,
            &self.edge_labels.each_ref().map(Some),
            &self.fixed,
            None,
            work,
        )
    }

    fn assert_unchanged_and_retry(&self) {
        assert_eq!(self.node_label.text, "node label");
        assert_eq!(self.fixed[0].unwrap().anchor, Anchor::UnlockedBottom);
        assert_eq!(self.fixed[0].unwrap().percentage, 0.45);
        assert!(self.fixed[1].is_none());
        assert_eq!(
            self.paths[0],
            [Point { x: 40.0, y: 20.0 }, Point { x: 300.0, y: 20.0 }]
        );
        let mut work = LabelWork::new(Cancellation::None, MAX_WORK).unwrap();
        let labels = self.run(&mut work).unwrap();
        assert!(labels.node_boxes[0].is_some());
        assert_eq!(labels.edge_labels[0].unwrap().percentage, 0.45);
        assert!(labels.edge_labels[1].is_some());
    }
}

#[test]
fn place_labels_cancellation_during_overlap_is_atomic() {
    use crate::limits::CancelReason;
    use std::cell::Cell;

    let fixture = AtomicPlacement::new();
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        // Initial and post-preflight polls precede the first overlap scan.
        (polls.get() == 3).then_some(CancelReason::Cancelled)
    };
    let mut work = LabelWork::new(Cancellation::Signal(&cancel), MAX_WORK).unwrap();
    assert!(matches!(fixture.run(&mut work), Err(Error::Cancelled)));
    assert_eq!(polls.get(), 3);
    fixture.assert_unchanged_and_retry();
}

#[test]
fn place_labels_work_limit_during_overlap_is_atomic() {
    let fixture = AtomicPlacement::new();
    let mut work = LabelWork::new(Cancellation::None, 160).unwrap();
    assert!(matches!(fixture.run(&mut work), Err(Error::WorkLimit)));
    fixture.assert_unchanged_and_retry();
}

#[test]
fn place_labels_panic_during_overlap_leaves_inputs_unchanged() {
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let fixture = AtomicPlacement::new();
    let polls = Cell::new(0);
    let panic_during_overlap = || {
        polls.set(polls.get() + 1);
        assert_ne!(polls.get(), 3, "label placement test panic");
        None
    };
    let mut work = LabelWork::new(Cancellation::Poll(&panic_during_overlap), MAX_WORK).unwrap();
    let error = catch_unwind(AssertUnwindSafe(|| fixture.run(&mut work)));
    let Err(error) = error else {
        panic!("label placement did not propagate panic")
    };
    let message = error.downcast_ref::<String>().unwrap();
    assert!(message.contains("label placement test panic"));
    assert_eq!(polls.get(), 3);
    fixture.assert_unchanged_and_retry();
}

#[test]
fn oversized_positioned_routes_fail_before_candidate_scratch_allocation() {
    let point = Point { x: 0.0, y: 0.0 };
    let paths = [vec![point; MAX_POSITIONED_ROUTE_POINTS - 1], vec![point; 2]];
    let mut work = LabelWork::new(Cancellation::None, MAX_WORK).unwrap();
    let measured = allocation_counter::measure(|| {
        assert!(matches!(
            place(
                Geometry {
                    nodes: &[],
                    paths: &paths,
                    shapes: None
                },
                &[],
                &[None; 2],
                &[None; 2],
                None,
                &mut work,
            ),
            Err(Error::WorkLimit)
        ));
    });
    assert_eq!(measured.count_total, 0);
}
