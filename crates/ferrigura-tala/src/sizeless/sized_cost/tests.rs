// SPDX-License-Identifier: MPL-2.0
// Ported from pinned D2 TALA: internal/placementcost/flow_continuity_test.go.

use super::{CommonUncle, EdgeCost, IncidentEdge, Work};
use crate::initialize::{Cell, Neighbor, placement_adjacency};
use crate::sizeless::GridCost;
use crate::{Edge, Graph, Node, NodeGeometry, Point};

fn bodies(points: &[Point]) -> Vec<NodeGeometry> {
    std::iter::once(Point { x: 0.0, y: 0.0 })
        .chain(points.iter().copied())
        .enumerate()
        .map(|(index, center)| NodeGeometry {
            id: index.to_string(),
            x: center.x - 20.0,
            y: center.y - 20.0,
            width: 40.0,
            height: 40.0,
        })
        .collect()
}

fn edge(neighbor: usize, incoming: bool) -> IncidentEdge {
    IncidentEdge {
        index: 0,
        neighbor,
        directed: true,
        outgoing: !incoming,
        labeled: false,
        paired_labels: 0,
    }
}

fn fixture(n: usize, incoming: &[bool]) -> EdgeCost {
    let mut adjacency = vec![Vec::new(); n];
    adjacency[0] = incoming
        .iter()
        .enumerate()
        .map(|(index, &incoming)| edge(index + 1, incoming))
        .collect();
    EdgeCost {
        source_terminal_captions: Vec::new(),
        adjacency,
        direction: None,
        directions: Vec::new(),
        cell_size: 40.0,
        turn_cost: 1.0,
        turn_cost_used: std::sync::atomic::AtomicBool::new(false),
        max_edge_length: 0.0,
        obstacle_order: (0..n).collect(),
        common_uncles: Vec::new(),
        source_common_uncles: Vec::new(),
        nears: Vec::new(),
        herds: Vec::new(),
        herd_fences: [0.0; 4],
        fixed_herds: Vec::new(),
        frames: None,
        frame_abductions: 0,
        clusters: Vec::new(),
        scoped_container: false,
        table_ports: Default::default(),
    }
}

#[test]
fn source_common_uncle_scoring_preserves_external_and_unplaced_siblings() {
    let mut scorer = fixture(2, &[]);
    let positions = bodies(&[Point { x: 0.0, y: 220.0 }]);
    let outside = |origin| CommonUncle::Outside {
        origin,
        size: [100.0, 40.0],
    };
    let diagonal = outside(Some(Point { x: 200.0, y: 100.0 }));
    let aligned = CommonUncle::Outside {
        origin: Some(Point { x: -20.0, y: 100.0 }),
        size: [40.0, 40.0],
    };
    let unplaced = outside(None);
    for (group, expected) in [
        (vec![CommonUncle::Local(0), unplaced], [0.0, 0.0]),
        (vec![CommonUncle::Local(0), diagonal], [1.0, 40.0]),
        (
            vec![CommonUncle::Local(0), CommonUncle::Local(1), unplaced],
            [2.0, 80.0],
        ),
        (
            vec![CommonUncle::Local(0), CommonUncle::Local(1), aligned],
            [0.0, 0.0],
        ),
    ] {
        scorer.set_source_common_uncles(vec![group]);
        let actual = [1.0, 40.0].map(|scale| {
            scorer
                .uncle_cost(0, &positions, scale, &mut Work::new(u64::MAX))
                .unwrap()
        });
        assert_eq!(actual, expected);
    }
}

#[test]
fn nested_vessel_keeps_pinned_direction_preference_in_size_aware_scores() {
    use super::{clusters::ClusterLink, node_scorer::NodeScoreOptions};
    use crate::layout_graph::leaf_clusters::Arrangement::{Column, Row};

    let link = ClusterLink {
        member: 5,
        vessel: 0,
        arrangement: Row,
        member_offset: Point { x: 0.0, y: 0.0 },
        member_width: 40.0,
        member_height: 40.0,
        other_external: None,
    };
    let mut scorer = fixture(2, &[false]);
    // Read from the pinned prepareNodeEdgeLength for the owning nested
    // scope, in both sized and sizeless modes.
    for (arrangement, compass) in [(Row, 4), (Column, 2)] {
        scorer.set_clusters(&[Some(ClusterLink {
            arrangement,
            ..link
        })]);
        for include_sizes in [false, true] {
            let options = NodeScoreOptions {
                include_sizes,
                ..NodeScoreOptions::sized(true)
            };
            scorer.direction = None;
            let inferred = scorer.prepare_direction(0, options);
            assert_eq!(
                (inferred.direction, inferred.desired, inferred.factor),
                (None, compass, 0.2)
            );

            scorer.direction = Some(-2);
            let explicit = scorer.prepare_direction(0, options);
            let factor = if include_sizes { 6.0 } else { 1.5 };
            assert_eq!(
                (explicit.direction, explicit.desired, explicit.factor),
                (Some(-2), -2, factor)
            );
        }
    }

    scorer.direction = None;
    scorer.set_clusters(&[]);
    let ordinary = scorer.prepare_direction(0, NodeScoreOptions::sized(true));
    assert_eq!(
        (ordinary.direction, ordinary.desired, ordinary.factor),
        (None, 3, 0.3)
    );
}

#[test]
fn flow_uses_raw_container_ownership_of_collapsed_members() {
    use super::clusters::ClusterLink;
    use crate::layout_graph::leaf_clusters::Arrangement::Column;

    let mut scorer = fixture(3, &[true, false]);
    scorer.adjacency[0][1].index = 1;
    scorer.set_clusters(&[
        Some(ClusterLink {
            member: 5,
            vessel: 1,
            arrangement: Column,
            member_offset: Point { x: 0.0, y: 0.0 },
            member_width: 40.0,
            member_height: 40.0,
            other_external: None,
        }),
        None,
    ]);
    let positions = bodies(&[Point { x: 0.0, y: 160.0 }, Point { x: 0.0, y: 260.0 }]);
    // In Go's root scope the authored node and detached member both have
    // no raw container. An enclosing frame removes the member from this vote.
    assert_eq!(scorer.flow_continuity(0, &positions), 2.0);
    scorer.set_scoped_container(true);
    assert_eq!(scorer.flow_continuity(0, &positions), 0.0);
}

#[test]
fn resolved_cluster_members_do_not_vote_as_direct_parallel_label_peers() {
    use super::{clusters::ClusterLink, node_scorer::NodeScoreOptions};
    use crate::layout_graph::leaf_clusters::Arrangement::Column;

    let mut scorer = fixture(4, &[false; 3]);
    for (index, edge) in scorer.adjacency[0].iter_mut().enumerate() {
        edge.index = index;
        edge.neighbor = 1;
        edge.labeled = true;
    }
    let options = NodeScoreOptions::sized(true);
    let explicit = scorer.prepare_direction(0, options);
    assert_eq!((explicit.desired, explicit.factor), (-2, 10.0));
    scorer.set_clusters(&[5, 6, 6].map(|member| {
        Some(ClusterLink {
            member,
            vessel: 1,
            arrangement: Column,
            member_offset: Point { x: 0.0, y: 0.0 },
            member_width: 40.0,
            member_height: 40.0,
            other_external: None,
        })
    }));
    let inferred = scorer.prepare_direction(0, options);
    assert_eq!((inferred.desired, inferred.factor), (3, 0.3));
    // Resolved label counts still distinguish the individual authored peers.
    assert_eq!(
        scorer.adjacency[0]
            .iter()
            .map(|edge| edge.paired_labels)
            .collect::<Vec<_>>(),
        [1, 2, 2]
    );
}

#[test]
fn flow_branches_reward_angular_room_for_fan_in_and_fan_out() {
    let mut crowded = None;
    for incoming in [false, true] {
        let cost = fixture(3, &[incoming, incoming]);
        let mut positions = bodies(&[Point { x: 0.0, y: 160.0 }, Point { x: 40.0, y: 160.0 }]);
        let value = cost.flow_continuity(0, &positions);
        if let Some(previous) = crowded {
            assert_eq!(value, previous);
        }
        assert!(value > 0.0);
        crowded = Some(value);
        (positions[2].x, positions[2].y) = (140.0, -20.0);
        assert_eq!(cost.flow_continuity(0, &positions), 0.0);
    }
}

#[test]
fn flow_reciprocal_pair_has_both_roles() {
    let positions = bodies(&[Point { x: 0.0, y: 160.0 }, Point { x: 96.0, y: 128.0 }]);
    let mut cost = fixture(3, &[true, false]);
    cost.adjacency[0].extend([edge(1, false), edge(2, true)]);
    assert!((cost.flow_continuity(0, &positions) - (1.8 + 0.6)).abs() < 1e-8);
    for _ in 0..2 {
        cost.adjacency[0].extend([edge(1, true), edge(2, false)]);
    }
    assert!((cost.flow_continuity(0, &positions) - (1.8 + 0.6)).abs() < 1e-8);
}

#[test]
fn flow_never_pairs_a_neighbor_with_itself() {
    let positions = bodies(&[Point { x: 0.0, y: 160.0 }]);
    let mut cost = fixture(2, &[true]);
    for index in 1..8 {
        cost.adjacency[0].push(edge(1, index % 2 == 0));
        assert_eq!(cost.flow_continuity(0, &positions), 0.0);
    }
}

#[test]
fn flow_parallel_edges_do_not_reweight_branches() {
    let points = [
        Point { x: 0.0, y: 160.0 },
        Point { x: 96.0, y: 128.0 },
        Point { x: -160.0, y: 0.0 },
    ];
    let positions = bodies(&points);
    let mut cost = fixture(positions.len(), &[false; 3]);
    for index in 0..6 {
        assert!((cost.flow_continuity(0, &positions) - 0.2).abs() < 1e-8);
        if index < 5 {
            cost.adjacency[0].push(edge(1, false));
        }
    }
}

#[test]
fn flow_evaluation_at_the_degree_limit_does_not_allocate() {
    use std::hint::black_box;

    let positions = bodies(&[Point { x: 0.0, y: 160.0 }, Point { x: 96.0, y: 128.0 }]);
    let mut cost = fixture(positions.len(), &[true, false]);
    cost.turn_cost = 120.0;
    for _ in 0..3 {
        cost.adjacency[0].extend([edge(1, false), edge(2, true)]);
    }
    let value = cost.flow_continuity(0, &positions);
    assert!(value > 0.0 && value <= 3.0 * cost.turn_cost);
    assert_eq!(value, 288.000_000_000_000_06);
    let control = allocation_counter::measure(|| {
        drop(black_box(Box::new(113_u64)));
    });
    assert!(control.count_total >= 1);
    let allocations = allocation_counter::measure(|| {
        for _ in 0..100 {
            black_box(cost.flow_continuity(0, black_box(&positions)));
        }
    });
    assert_eq!(allocations.count_total, 0);

    cost.adjacency[0].push(edge(1, false));
    assert_eq!(cost.flow_continuity(0, &[]), 0.0);
}

#[test]
fn directed_flow_has_the_same_cost_under_rotation_and_source_arrows() {
    for rotation in 0..4 {
        let rotate = |mut p: Point| {
            for _ in 0..rotation {
                (p.x, p.y) = (-p.y, p.x);
            }
            p
        };
        let mut costs = Vec::new();
        for outgoing in [
            Point { x: 0.0, y: 160.0 },
            Point { x: 160.0, y: 0.0 },
            Point { x: 40.0, y: -160.0 },
        ] {
            let positions = bodies(&[rotate(Point { x: 0.0, y: -160.0 }), rotate(outgoing)]);
            let edges = [(1, 0), (0, 2)];
            let check = |arrows| {
                let graph = flow_graph(&positions, &edges, arrows, true);
                let mut cost = EdgeCost::new(&graph, &positions, 40.0, &[0, 1, 2]).unwrap();
                cost.restore_full_turn_cost();
                cost.flow_continuity(0, &positions)
            };
            let actual = check(0);
            assert!((check(0b11) - actual).abs() < 1e-8);
            costs.push(actual);
        }
        assert!(costs[0] == 0.0 && costs[0] < costs[1] && costs[1] < costs[2]);
        assert_eq!(
            costs.iter().map(|cost| cost.to_bits()).collect::<Vec<_>>(),
            [0, 0x403e_0000_0000_0000, 0x404d_8d58_e222_c215],
        );
    }
}

#[test]
fn reciprocal_flow_ignores_declaration_order_and_arrow_side() {
    let positions = bodies(&[Point { x: 0.0, y: -160.0 }, Point { x: 160.0, y: 0.0 }]);
    let endpoints = [(1, 0), (0, 2), (0, 1)];
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        for source_arrows in 0..8 {
            let mut graph = flow_graph(&positions, &endpoints, source_arrows, true);
            let edges = std::mem::take(&mut graph.edges);
            let mut indexed: Vec<_> = edges.into_iter().map(Some).collect();
            graph.edges = order
                .into_iter()
                .map(|index| indexed[index].take().unwrap())
                .collect();
            let scorer = || {
                let mut cost = EdgeCost::new(&graph, &positions, 40.0, &[0, 1, 2]).unwrap();
                cost.restore_full_turn_cost();
                cost
            };
            let prepared = scorer();
            assert_eq!(
                prepared.flow_continuity(0, &positions),
                prepared.turn_cost()
            );
            let score =
                |cost: &EdgeCost| cost.score(0, &positions, &mut Work::new(u64::MAX)).unwrap();
            let actual = score(&prepared);
            assert_eq!(actual.to_bits(), score(&scorer()).to_bits());
            assert_eq!(actual, 420.0);
            digest = (digest ^ actual.to_bits()).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(digest, 0x30c1_945a_1cd8_d6e5);
}

#[test]
fn whole_node_score_includes_live_flow_only_in_sized_placement() {
    let initial = bodies(&[Point { x: 0.0, y: -160.0 }, Point { x: 0.0, y: 160.0 }]);
    let endpoints = [(1, 0), (0, 2)];
    let graphs = [
        flow_graph(&initial, &endpoints, 0, true),
        flow_graph(&initial, &endpoints, 0, false),
    ];
    let sized = |graph: &Graph, registered: bool| {
        let mut scorer = EdgeCost::new(graph, &initial, 40.0, &[0, 1, 2]).unwrap();
        scorer.restore_full_turn_cost();
        if !registered {
            scorer.obstacle_order.clear();
        }
        scorer
    };
    // The original Go test doesn't register its nodes in the root container.
    // Cover that fixture and the obstacle membership of real measured flowcharts.
    let prepared = [false, true].map(|registered| graphs.each_ref().map(|g| sized(g, registered)));
    let adjacency = graphs
        .each_ref()
        .map(|graph| placement_adjacency(graph).unwrap());
    let grid_score = |adjacency: &[Vec<Neighbor>], cells: &[Cell]| {
        let cost = GridCost {
            adjacency,
            nears: &[],
            common_uncles: &[],
            source_common_uncles: &[],
            placement_limits: &[],
            measured: &graphs[0].nodes,
            directions: crate::initialize::GridDirections {
                authored: None,
                vessels: &[],
            },
            penalize_direction: false,
        };
        cost.score(cells, 0, &mut Work::new(u64::MAX)).unwrap() * 40.0
    };
    for (cell, turns, pinned_sized, pinned_sizeless) in [
        ((0, 4), 0.0, [[240.0, 240.0]; 2], 320.0),
        ((4, 0), 1.0, [[270.0, 240.0]; 2], 320.0),
        ((0, -8), 2.0, [[460.0, 400.0], [520.0, 460.0]], 480.0),
        ((0, 4), 0.0, [[240.0, 240.0]; 2], 320.0),
    ] {
        let mut positions = initial.clone();
        positions[2].x = f64::from(cell.0) * 40.0 - 20.0;
        positions[2].y = f64::from(cell.1) * 40.0 - 20.0;
        let score = |cost: &EdgeCost| {
            cost.score_with_direction(0, &positions, &mut Work::new(u64::MAX), false)
                .unwrap()
        };
        for (index, prepared) in prepared.iter().enumerate() {
            assert_eq!(prepared[0].turn_cost(), 30.0);
            assert_eq!(prepared[1].turn_cost(), prepared[0].turn_cost());
            let measured = prepared.each_ref().map(score);
            let direct = graphs
                .each_ref()
                .map(|graph| score(&sized(graph, index == 1)));
            assert_eq!(measured.map(f64::to_bits), direct.map(f64::to_bits));
            assert_eq!(measured, pinned_sized[index]);
            assert_eq!(measured[0] - measured[1], turns * prepared[0].turn_cost());
        }

        let cells = [(0, 0), (0, -4), cell];
        let reused_grid = adjacency.each_ref().map(|adj| grid_score(adj, &cells));
        let direct_grid = graphs.each_ref().map(|graph| {
            let adjacent = placement_adjacency(graph).unwrap();
            grid_score(&adjacent, &cells)
        });
        assert_eq!(reused_grid.map(f64::to_bits), direct_grid.map(f64::to_bits));
        assert_eq!(reused_grid, [pinned_sizeless; 2]);
    }
}

fn flow_graph(
    positions: &[NodeGeometry],
    semantic_endpoints: &[(usize, usize)],
    source_arrows: u8,
    directed: bool,
) -> Graph {
    Graph {
        direction: None,
        nodes: positions
            .iter()
            .map(|body| Node {
                id: body.id.clone(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rectangle".into(),
                width: body.width,
                height: body.height,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: semantic_endpoints
            .iter()
            .enumerate()
            .map(|(index, &(from, to))| {
                let source_only = source_arrows & (1 << index) != 0;
                let (from, to) = if source_only { (to, from) } else { (from, to) };
                Edge {
                    id: index.to_string(),
                    source: positions[from].id.clone(),
                    target: positions[to].id.clone(),
                    source_arrow: directed && source_only,
                    target_arrow: directed && !source_only,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                }
            })
            .collect(),
    }
}
