// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length_fanout_test,edge_length_session_test}.go.

use std::cell::Cell;

use super::{EdgeLengthSession, PlacementOrder, Refinement, Work, graph_with_bodies};
use crate::layout_graph::{
    LayoutEdge, LayoutGraph, LayoutNode, Shape, tree_preprocess::TreePreprocess,
};
use crate::limits::Cancellation;
use crate::sizeless::refinement::{Compound, NodeScoreOptions, cell_size};
use crate::{Graph, NodeGeometry};

#[test]
fn session_without_done_delegates_full_graph_score_and_polls() {
    let (graph, mut bodies, order, layout_graph) = large_edge_length_graph();
    let topology = TreePreprocess::from_authored(&layout_graph);
    let make = |bodies: &[NodeGeometry]| {
        let mut refinement = Refinement::for_positioned_graph(
            &graph,
            bodies,
            PlacementOrder {
                obstacles: &order,
                entities: &order,
            },
            cell_size(bodies),
        )
        .unwrap();
        refinement.compound = Some(Compound::new(
            &layout_graph,
            &topology,
            Vec::new(),
            Vec::new(),
        ));
        refinement.configure_compound_scorer().unwrap();
        refinement
    };
    let mut session = EdgeLengthSession::new(&make(&bodies));
    let expected = [
        0x4161_0163_fcf2_4744,
        0x4161_0160_bcf2_4744,
        0x4161_0160_bcf2_4744,
    ];
    for (step, expected) in expected.into_iter().enumerate() {
        bodies[step].x += 13.0;
        bodies[step].y += 7.0;
        for &child in &layout_graph.nodes[step].children {
            bodies[child].x += 13.0;
            bodies[child].y += 7.0;
        }
        let checks = Cell::new(0_u32);
        let poll = || {
            checks.set(checks.get() + 1);
            None
        };
        let ctx = Cancellation::Poll(&poll);
        let got = session
            .score(&make(&bodies), &mut Work::new(u64::MAX), false, ctx)
            .unwrap();
        let session_checks = checks.replace(0);
        let reference = make(&bodies);
        let plain = reference
            .score_with_cancellation(&mut Work::new(u64::MAX), true, ctx)
            .unwrap();
        assert_eq!(got.to_bits(), plain.to_bits());
        assert_eq!(session_checks, checks.get());
        assert!(session.topology.is_none() && session.base.is_none() && session.trial.is_none());
        assert_eq!(got.to_bits(), expected, "step {step}");
        assert_eq!(session_checks, 6_378, "step {step}");
    }
}

fn large_edge_length_graph() -> (Graph, Vec<NodeGeometry>, Vec<usize>, LayoutGraph) {
    let mut positions = vec![(-600.0, -500.0, 400.0, 300.0)];
    let mut parents = vec![None];
    let mut edges = Vec::new();
    let mut labels = Vec::new();
    for i in 0..150_usize {
        let val = u32::try_from(i).unwrap();
        let parent = (i % 25 == 3).then_some(0);
        let (x, y) = if parent.is_some() {
            (
                -580.0 + f64::from(val % 5 * 40),
                -480.0 + f64::from(val % 3 * 30),
            )
        } else {
            (
                f64::from(val % 15 * 60),
                f64::from(val / 15 * 45 + val % 4 * 3),
            )
        };
        positions.push((x, y, 20.0 + f64::from(val % 7), 10.0 + f64::from(val % 3)));
        parents.push(parent);
        if i > 0 {
            if i % 9 == 0 {
                labels.push(edges.len());
            }
            edges.push((i, i + 1));
        }
        if i >= 17 && i % 4 == 1 {
            edges.push((i + 1, i - 16));
        }
    }
    edges.push((0, 1));
    positioned_fixture(&positions, parents, edges, &labels, |index| {
        if index == 0 {
            1000
        } else {
            i64::try_from(index).unwrap()
        }
    })
}

fn wide_symmetry_graph() -> (Graph, Vec<NodeGeometry>, Vec<usize>, LayoutGraph) {
    let mut positions = vec![(1000.0, 1000.0, 40.0, 40.0)];
    let mut parents = vec![None];
    let mut edges = Vec::new();
    let mut previous = None;
    for i in 0..20 {
        for side in [-1.0, 1.0] {
            let n = positions.len();
            let offset = f64::from(100 + 40 * (i % 5));
            let fixed = 1005.0 + f64::from(i / 5) * 50.0;
            let varying = 1005.0 + side * offset;
            let (x, y) = if i % 2 == 0 {
                (varying, fixed)
            } else {
                (fixed, varying)
            };
            positions.push((x, y, 30.0, 30.0));
            parents.push(None);
            edges.push((0, n));
            if i % 7 == 0 {
                edges.push((n, 0));
            }
            if let Some(previous) = previous
                && i % 3 == 0
            {
                edges.push((previous, n));
            }
            previous = Some(n);
        }
    }
    let container = positions.len();
    positions.push((1500.0, 1500.0, 300.0, 300.0));
    parents.push(None);
    for index in 0..3_i32 {
        let child = positions.len();
        positions.push((1550.0 + f64::from(index) * 60.0, 1550.0, 30.0, 30.0));
        parents.push(Some(container));
        edges.push((child, 0));
        edges.push((child, usize::try_from(2 + index).unwrap()));
    }
    edges.push((container, 0));
    positioned_fixture(&positions, parents, edges, &[], |index| {
        i64::try_from(index + 1).unwrap()
    })
}

type TestFixture = (Graph, Vec<NodeGeometry>, Vec<usize>, LayoutGraph);

fn positioned_fixture(
    positions: &[(f64, f64, f64, f64)],
    parents: Vec<Option<usize>>,
    edges: Vec<(usize, usize)>,
    labels: &[usize],
    id: impl Fn(usize) -> i64,
) -> TestFixture {
    let (mut graph, bodies, order) = graph_with_bodies(positions, &edges);
    for &edge in labels {
        graph.edges[edge].label = "label".to_owned();
        graph.edges[edge].label_width = 20.0;
        graph.edges[edge].label_height = 8.0;
    }
    let mut nodes: Vec<_> = positions
        .iter()
        .enumerate()
        .map(|(index, &(_, _, width, height))| LayoutNode {
            id: id(index),
            input_index: index,
            absolute_id: index.to_string(),
            parent: parents[index],
            children: Vec::new(),
            incident_edges: Vec::new(),
            direction: None,
            shape: Shape::Square,
            width,
            height,
            label: None,
            desired_width: None,
            desired_height: None,
            fixed_top_left: None,
            packing_decoration: Default::default(),
        })
        .collect();
    let mut roots = Vec::new();
    for (index, parent) in parents.into_iter().enumerate() {
        if let Some(parent) = parent {
            nodes[parent].children.push(index);
        } else {
            roots.push(index);
        }
    }
    let edges = edges
        .into_iter()
        .enumerate()
        .map(|(edge, (from, to))| {
            nodes[from].incident_edges.push(edge);
            nodes[to].incident_edges.push(edge);
            LayoutEdge {
                id: 0,
                absolute_id: edge.to_string(),
                from,
                to,
                source_arrow: false,
                target_arrow: false,
                reversed_for_layout: false,
                min_width: 0.0,
                min_height: 0.0,
                label: None,
                border_radius: None,
                is_curve: false,
            }
        })
        .collect();
    (
        graph,
        bodies,
        order,
        LayoutGraph {
            direction: None,
            roots,
            nodes,
            edges,
        },
    )
}

#[test]
fn positioned_compound_session_reuses_terms_across_live_source_trials() {
    assert_positioned_fixture_trials(
        large_edge_length_graph(),
        [
            [0x4303_6387_e0c3_4508, 0xfee9_9ca9_c0f7_b5c9],
            [0xb159_5d1f_bca9_c281, 0x1df9_ed6e_28e3_c97a],
            [0x133b_cd0d_0eb5_d706, 0xc38b_7179_7a07_aa15],
        ],
    );
}

#[test]
fn wide_symmetry_session_reuses_terms_across_live_source_trials() {
    assert_positioned_fixture_trials(
        wide_symmetry_graph(),
        [
            [0x8b3e_0709_b223_b80d, 0x64f6_34b8_61e9_fbb6],
            [0x987e_3115_4ae9_bbbf, 0xe7ce_586d_2824_c1fe],
            [0xa7c1_2754_a611_cf3c, 0x09f8_56f1_32f4_78b3],
        ],
    );
}

fn assert_positioned_fixture_trials(
    (graph, bodies, order, layout_graph): TestFixture,
    digests: [[u64; 2]; 3],
) {
    let topology = TreePreprocess::from_authored(&layout_graph);
    let mut refinement = Refinement::for_positioned_graph(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
        cell_size(&bodies),
    )
    .unwrap();
    refinement.compound = Some(Compound::new(
        &layout_graph,
        &topology,
        Vec::new(),
        Vec::new(),
    ));
    refinement.configure_compound_scorer().unwrap();
    assert_replayed_digests(&mut refinement, &layout_graph, &bodies, digests);
}

fn assert_replayed_digests(
    refinement: &mut Refinement<'_>,
    layout_graph: &LayoutGraph,
    bodies: &[NodeGeometry],
    digests: [[u64; 2]; 3],
) {
    use super::super::workers::helper_count;

    for workers in [1, 8] {
        // Both processor settings take the same inline path for wide and
        // clustered fixtures. The large fixture also exercises real helpers.
        if workers == 8 && helper_count(bodies.len(), layout_graph.edges.len(), workers) == 0 {
            continue;
        }
        for (seed, [arm, x86]) in (1..=3).zip(digests) {
            refinement.nodes.clone_from_slice(bodies);
            let (digest, reuse) = run_source_trials(refinement, layout_graph, seed, workers);
            assert!(reuse > 0, "seed {seed}, workers {workers}");
            if cfg!(target_arch = "aarch64") {
                assert_eq!(digest, arm, "seed {seed}, workers {workers}");
            } else if cfg!(target_arch = "x86_64") {
                assert_eq!(digest, x86, "seed {seed}, workers {workers}");
            }
        }
    }
}

fn run_source_trials(
    refinement: &mut Refinement<'_>,
    layout_graph: &LayoutGraph,
    seed: i64,
    workers: usize,
) -> (u64, usize) {
    let options = NodeScoreOptions {
        include_sizes: true,
        enforce_gap: seed == 3,
        penalize_direction: seed != 2,
    };
    let mut work = Work::new(u64::MAX);
    refinement
        .score_with_options(&mut work, options, Cancellation::None)
        .unwrap();
    let mut session = EdgeLengthSession::with_options(refinement, options);
    let mut motions = Vec::new();
    let mut random = crate::go_rand::GoRand::new(seed);
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    let mut reuse = 0_usize;
    let moves = |node: usize, dx: f64, dy: f64, slots: &mut [NodeGeometry]| {
        slots[node].x += dx;
        slots[node].y += dy;
        for &child in &layout_graph.nodes[node].children {
            slots[child].x += dx;
            slots[child].y += dy;
        }
    };
    for step in 0..400 {
        match random.int31n(10) {
            action @ 0..=5 => {
                let node = random.int31n(refinement.nodes.len());
                motions.push((node, refinement.nodes[node].clone()));
                if action < 5 {
                    let mut dx = i32::try_from(random.int31n(200)).unwrap() - 100;
                    let dy = i32::try_from(random.int31n(200)).unwrap() - 100;
                    if random.int31n(8) == 0 {
                        dx *= 40;
                    }
                    moves(node, f64::from(dx), f64::from(dy), &mut refinement.nodes);
                } else {
                    refinement.nodes[node].width +=
                        f64::from(i32::try_from(random.int31n(30)).unwrap() - 10);
                }
            }
            6 | 7 => {
                for (node, body) in motions.drain(..).rev() {
                    let current = &refinement.nodes[node];
                    moves(
                        node,
                        body.x - current.x,
                        body.y - current.y,
                        &mut refinement.nodes,
                    );
                    refinement.nodes[node].width = body.width;
                    refinement.nodes[node].height = body.height;
                }
            }
            _ => {}
        }
        let reference = refinement
            .graph_score_with_workers(&mut work, options, workers)
            .unwrap();
        if let Some(base) = session.base.as_ref() {
            let (_, geometry, _) = session.state(refinement);
            let terms = session
                .topology
                .as_ref()
                .unwrap()
                .positioned_terms
                .as_ref()
                .unwrap();
            reuse += terms.reusable_terms(base, &geometry);
        }
        let score = if random.int31n(4) == 0 {
            session.score_base(refinement, &mut work)
        } else {
            session.score_trial(refinement, &mut work)
        }
        .unwrap();
        let crossings = session.crossings(refinement, &mut work).unwrap();
        assert_eq!(
            score.to_bits(),
            reference.edge_length.to_bits(),
            "step {step}"
        );
        assert_eq!(crossings, reference.crossings, "step {step}");
        digest = (digest ^ score.to_bits()).wrapping_mul(0x0100_0000_01b3);
        digest = (digest ^ u64::from(crossings)).wrapping_mul(0x0100_0000_01b3);
    }
    (digest, reuse)
}

#[test]
fn collapsed_cluster_session_reuses_terms_with_live_common_uncle_and_herd_geometry() {
    use crate::layout_graph::HerdSide;
    use crate::sizeless::HerdFence;

    let (graph, bodies, order, layout_graph) = collapsed_cluster_graph();
    let topology = TreePreprocess::from_authored(&layout_graph);
    let mut refinement = Refinement::for_positioned_graph(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
        45.0,
    )
    .unwrap();
    let mut nears = vec![Vec::new(); bodies.len()];
    nears[1].push(4);
    nears[4].push(1);
    let mut fences = vec![None; bodies.len()];
    fences[2] = Some(HerdFence {
        side: HerdSide::Top,
        coordinate: 380.0,
    });
    let mut compound = Compound::new(&layout_graph, &topology, nears, fences);
    compound.common_uncles.resize_with(bodies.len(), Vec::new);
    compound.common_uncles[6] = vec![6, 7];
    refinement.compound = Some(compound);
    refinement.configure_compound_scorer().unwrap();
    // Go computes CellSize before collapsing equivalent leaves. Their active
    // vessels retain their original manual dimensions for all three trials.
    refinement
        .scorer
        .set_clusters(&source_cluster_links(graph.edges.len()));
    assert_replayed_digests(
        &mut refinement,
        &layout_graph,
        &bodies,
        [
            [0x2d57_1c6c_91ba_ec54, 0xc5e7_0d11_fd27_f534],
            [0x814f_ca5c_bd4e_7107, 0x814f_ca5c_bd4e_7107],
            [0x0020_89a2_23a3_6722, 0x0020_89a2_23a3_6722],
        ],
    );
}

fn collapsed_cluster_graph() -> TestFixture {
    let positions = [
        (900.0, 0.0, 400.0, 300.0),
        (0.0, 400.0, 60.0, 40.0),
        (220.0, 400.0, 60.0, 40.0),
        (440.0, 400.0, 60.0, 40.0),
        (660.0, 400.0, 60.0, 40.0),
        (920.0, 20.0, 50.0, 40.0),
        (1000.0, 20.0, 50.0, 40.0),
        (1080.0, 120.0, 50.0, 40.0),
        (0.0, 520.0, 40.0, 130.0),
        (220.0, 520.0, 40.0, 130.0),
        (440.0, 520.0, 40.0, 130.0),
        (660.0, 520.0, 40.0, 130.0),
    ];
    let parents = vec![
        None,
        None,
        None,
        None,
        None,
        Some(0),
        Some(0),
        Some(0),
        None,
        None,
        None,
        None,
    ];
    let edges = vec![
        (1, 8),
        (1, 8),
        (1, 8),
        (2, 9),
        (2, 9),
        (2, 9),
        (1, 2),
        (3, 10),
        (3, 10),
        (3, 10),
        (2, 3),
        (4, 11),
        (4, 11),
        (4, 11),
        (3, 4),
        (5, 6),
        (6, 3),
        (7, 4),
        (0, 1),
    ];
    let ids = [
        1,
        2,
        6,
        10,
        14,
        18,
        19,
        20,
        5_577_006_791_947_779_410,
        8_674_665_223_082_153_551,
        6_129_484_611_666_145_821,
        4_037_200_794_235_010_051,
    ];
    positioned_fixture(&positions, parents, edges, &[1, 4, 8, 12], |slot| ids[slot])
}

fn source_cluster_links(edge_count: usize) -> Vec<Option<crate::sizeless::ClusterLink>> {
    use crate::Point;
    use crate::layout_graph::leaf_clusters::Arrangement;
    use crate::sizeless::ClusterLink;
    let native_edges = [0, 3, 7, 11];
    let mut links = vec![None; edge_count];
    for (i, edge) in native_edges.into_iter().enumerate() {
        for slot in 0..3 {
            links[edge + slot] = Some(ClusterLink {
                member: i64::try_from(3 + 4 * i + slot).unwrap(),
                vessel: 8 + i,
                arrangement: Arrangement::Column,
                member_offset: Point {
                    x: f64::from(u32::try_from(slot * 70).unwrap()),
                    y: 0.0,
                },
                member_width: 40.0,
                member_height: 30.0,
                other_external: None,
            });
        }
    }
    links
}

mod workers;
