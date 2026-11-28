// SPDX-License-Identifier: MPL-2.0
// From pinned D2 TALA: internal/placement/centered_neighbors_test.go and
// internal/placementcost/symmetry_test.go.

use super::*;

pub(super) fn graph_with_bodies(
    positions: &[(f64, f64, f64, f64)],
    edges: &[(usize, usize)],
) -> (Graph, Vec<NodeGeometry>, Vec<usize>) {
    let bodies = positions
        .iter()
        .enumerate()
        .map(|(index, &(x, y, width, height))| NodeGeometry {
            id: index.to_string(),
            x,
            y,
            width,
            height,
        })
        .collect::<Vec<_>>();
    let graph = Graph {
        direction: None,
        nodes: bodies
            .iter()
            .map(|body| crate::Node {
                id: body.id.clone(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rect".to_owned(),
                width: body.width,
                height: body.height,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: edges
            .iter()
            .enumerate()
            .map(|(index, &(source, target))| crate::Edge {
                id: index.to_string(),
                source: source.to_string(),
                target: target.to_string(),
                source_arrow: false,
                target_arrow: false,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    };
    let order = (0..bodies.len()).collect();
    (graph, bodies, order)
}

// D2 internal/placement/cluster_optimization_test.go and
// cluster_optimization_atomicity_test.go share these two measured members.
fn cluster_flip_fixture(
    desired: crate::layout_graph::leaf_clusters::Arrangement,
) -> (ClusterRefinement, Vec<Option<ClusterLink>>) {
    use crate::layout_graph::leaf_clusters::Arrangement;

    let members = [0.0, 220.0]
        .into_iter()
        .zip(3..=4)
        .map(|(y, id)| ClusterMember {
            id,
            offset: Point { x: 0.0, y },
            width: 200.0,
            height: 100.0,
        })
        .collect::<Vec<_>>();
    let links = [1, 0]
        .into_iter()
        .flat_map(|external| {
            members.iter().map(move |member| {
                Some(ClusterLink {
                    member: member.id,
                    vessel: 2,
                    arrangement: Arrangement::Column,
                    member_offset: member.offset,
                    member_width: member.width,
                    member_height: member.height,
                    other_external: Some(external),
                })
            })
        })
        .collect();
    (
        ClusterRefinement {
            vessel: 2,
            arrangement: Arrangement::Column,
            desired,
            external: vec![0, 1],
            members,
            padding: 0.0,
        },
        links,
    )
}

const CLUSTER_FLIP_POSITIONS: [(f64, f64, f64, f64); 3] = [
    (1000.0, 1000.0, 200.0, 100.0),
    (1000.0, 1660.0, 200.0, 100.0),
    (1000.0, 1220.0, 200.0, 320.0),
];
const CLUSTER_FLIP_EDGES: [(usize, usize); 4] = [(0, 2), (0, 2), (2, 1), (2, 1)];

#[test]
fn compound_alignment_retains_the_first_peer_weight_after_gap_normalization() {
    let mut graph = Graph {
        nodes: Vec::new(),
        edges: Vec::new(),
        direction: Some("LR".to_owned()),
    };
    let shapes = ["diam", "circle", "stadium", "cylinder", "hexagon"];
    for frame in 0..3 {
        let parent = format!("Group{frame}");
        graph.nodes.push(crate::Node {
            id: parent.clone(),
            parent_id: None,
            direction: None,
            is_group: true,
            shape: "rect".to_owned(),
            width: 0.0,
            height: 0.0,
            label: parent.clone(),
            label_width: 38.0,
            label_height: 18.0,
        });
        let mut connect = |a: (usize, usize), b: (usize, usize)| {
            let source = format!("Group{}_Node{}", a.0, a.1);
            let target = format!("Group{}_Node{}", b.0, b.1);
            graph.edges.push(crate::Edge {
                id: format!("{source}_{target}_0"),
                source,
                target,
                source_arrow: false,
                target_arrow: true,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            });
        };
        for child in 0..3 {
            let id = format!("{parent}_Node{child}");
            let shape = shapes[frame + child];
            graph.nodes.push(crate::Node {
                id: id.clone(),
                parent_id: Some(parent.clone()),
                direction: None,
                is_group: false,
                shape: shape.to_owned(),
                width: 82.0,
                height: if shape == "circle" { 82.0 } else { 50.0 },
                label: id,
                label_width: 38.0,
                label_height: 18.0,
            });
            connect((frame, child), (frame, (child + 1) % 3));
        }
        if frame > 0 {
            connect((frame - 1, 1), (frame, 0));
            connect((frame, 1), (frame - 1, 0));
        }
    }

    // The pinned Go reference's Rescale checkpoint for seed 3. The first
    // AlignAxes sets the peer weight, and the second use of it changes the
    // accepted alignment after Equidistance.
    let expected = [
        [1516.0, 1516.0, 366.0, 406.0],
        [1576.0, 1592.0, 82.0, 50.0],
        [1740.0, 1576.0, 82.0, 82.0],
        [1658.0, 1812.0, 82.0, 50.0],
        [1516.0, 1088.0, 366.0, 334.0],
        [1658.0, 1148.0, 82.0, 82.0],
        [1576.0, 1312.0, 82.0, 50.0],
        [1740.0, 1312.0, 82.0, 50.0],
        [1000.0, 1052.0, 366.0, 370.0],
        [1142.0, 1312.0, 82.0, 50.0],
        [1224.0, 1112.0, 82.0, 50.0],
        [1060.0, 1148.0, 82.0, 50.0],
    ];
    let bodies = crate::layout_graph::compound_routing_bodies(&graph, 3).unwrap();
    assert_eq!(bodies.len(), expected.len());
    for ((body, input), coordinates) in bodies.iter().zip(&graph.nodes).zip(expected) {
        assert_eq!(body.id, input.id);
        assert_eq!([body.x, body.y, body.width, body.height], coordinates);
    }
}

#[test]
fn flip_clusters_gap_reduce() {
    use crate::layout_graph::leaf_clusters::Arrangement;

    let (graph, bodies, order) = graph_with_bodies(&CLUSTER_FLIP_POSITIONS, &CLUSTER_FLIP_EDGES);
    let mut stage = Refinement::new(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
    )
    .unwrap();
    let (mut cluster, mut links) = cluster_flip_fixture(Arrangement::Row);
    stage.scorer.set_clusters(&links);
    assert_eq!(
        stage.optimize_clusters(
            std::slice::from_mut(&mut cluster),
            &mut links,
            false,
            &mut Work::new(MAX_OPTIMIZATION_WORK)
        ),
        Ok(true)
    );
    assert_eq!(&stage.nodes[..2], &bodies[..2]);
    let vessel = &stage.nodes[2];
    assert_eq!(
        (vessel.x, vessel.y, vessel.width, vessel.height),
        (890.0, 1220.0, 420.0, 100.0)
    );
    assert_eq!(cluster.arrangement, Arrangement::Row);
    assert_eq!(cluster.desired, Arrangement::Row);
    assert_eq!(cluster.padding, 20.0);
    assert_eq!(cluster.members[0].offset, Point { x: 0.0, y: 0.0 });
    assert_eq!(cluster.members[1].offset, Point { x: 220.0, y: 0.0 });
    assert_eq!(links[1].unwrap().member_offset, cluster.members[1].offset);
}

#[test]
fn optimize_clusters_rejected_flip_retains_desired_arrangement() {
    use crate::layout_graph::leaf_clusters::Arrangement;

    let positions = [
        CLUSTER_FLIP_POSITIONS.as_slice(),
        &[(900.0, 1220.0, 90.0, 100.0), (1210.0, 1220.0, 200.0, 100.0)],
    ]
    .concat();
    let (graph, bodies, order) = graph_with_bodies(&positions, &CLUSTER_FLIP_EDGES);
    let mut stage = Refinement::new(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
    )
    .unwrap();
    let (mut cluster, mut links) = cluster_flip_fixture(Arrangement::Column);
    stage.scorer.set_clusters(&links);
    assert_eq!(
        stage.optimize_clusters(
            std::slice::from_mut(&mut cluster),
            &mut links,
            false,
            &mut Work::new(MAX_OPTIMIZATION_WORK)
        ),
        Ok(false)
    );
    assert_eq!(stage.nodes, bodies);
    assert_eq!(cluster.arrangement, Arrangement::Column);
    assert_eq!(cluster.desired, Arrangement::Row);
    assert_eq!(cluster.padding, 0.0);
}

#[test]
fn symmetry_uses_the_exact_peer_centerline() {
    let positions = [
        (300.0, 400.0, 80.0, 60.0),
        (0.0, 220.0, 80.0, 60.0),
        (250.0, 200.0, 80.0, 100.0),
        (375.0, 220.0, 80.0, 60.0),
    ];
    for transpose in [false, true] {
        let positions = positions.map(|(x, y, w, h)| {
            if transpose {
                (y, x, h, w)
            } else {
                (x, y, w, h)
            }
        });
        let (graph, bodies, order) = graph_with_bodies(&positions, &[(0, 1), (0, 2), (0, 3)]);
        let mut stage = Refinement::new(
            &graph,
            &bodies,
            PlacementOrder {
                obstacles: &order,
                entities: &order,
            },
        )
        .unwrap();
        assert!(stage.axis_score(&[1, 2, 3]) > 1.0);
        stage
            .balance_symmetry(&mut Work::new(MAX_OPTIMIZATION_WORK))
            .unwrap();
        let center = stage.center(0);
        assert_eq!(if transpose { center.y } else { center.x }, 227.0);
    }
}

#[test]
fn equidistance_leaves_already_centered_nodes_in_place() {
    let (graph, bodies, order) = graph_with_bodies(
        &[
            (0.0, 0.0, 40.0, 40.0),
            (120.0, 0.0, 40.0, 40.0),
            (240.0, 0.0, 40.0, 40.0),
        ],
        &[(0, 1), (1, 2)],
    );
    let mut stage = Refinement::new(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
    )
    .unwrap();
    assert_eq!(
        stage.equidistance(&mut Work::new(MAX_OPTIMIZATION_WORK)),
        Ok(false)
    );
    assert_eq!(stage.nodes, bodies);
}

#[test]
fn axis_score_matches_the_go_alignment_cases() {
    let (graph, bodies, order) = graph_with_bodies(
        &[
            (0.0, 0.0, 101.0, 10.0),
            (0.0, 100.0, 100.0, 10.0),
            (0.0, 200.0, 100.0, 10.0),
        ],
        &[],
    );
    let mut stage = Refinement::new(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
    )
    .unwrap();
    assert_eq!(stage.axis_score(&[0, 1]), 1.0);
    assert_eq!(stage.axis_score(&[0, 1, 2]), 1.0);
    stage.nodes[2].x = 70.0;
    assert_eq!(stage.axis_score(&[0, 1, 2]), 1.33 / 2.0);
    stage.nodes[1].x = 700.0;
    stage.nodes[1].y = 200.0;
    assert_eq!(stage.axis_score(&[0, 1, 2]), 0.0);
    stage.nodes[1].x = -70.0;
    stage.nodes[1].y = 100.0;
    assert_eq!(stage.axis_score(&[0, 1, 2]), 0.66 / 2.0);
    stage.nodes[1].x = 30.0;
    stage.nodes[2].x = 30.0;
    assert_eq!(stage.axis_score(&[0, 1, 2]), (0.66 + 0.66) / 2.0);
}

#[test]
fn normalization_commits_a_smaller_gap_without_replacing_the_position() {
    let (graph, bodies, order) = graph_with_bodies(
        &[(0.0, 0.0, 10.0, 10.0), (1000.0, 0.0, 10.0, 10.0)],
        &[(0, 1)],
    );
    let mut stage = Refinement::new(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
    )
    .unwrap();
    let position = std::ptr::addr_of!(stage.nodes[1].x);
    assert_eq!(
        stage.normalize_gaps(&mut Work::new(MAX_OPTIMIZATION_WORK)),
        Ok(true)
    );
    assert_eq!(std::ptr::addr_of!(stage.nodes[1].x), position);
    assert_eq!(stage.nodes[1].x, 160.0);
    assert_eq!(cell_size(&stage.nodes), 10.0);
}
