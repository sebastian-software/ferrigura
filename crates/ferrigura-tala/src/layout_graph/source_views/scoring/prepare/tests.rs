// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length,label_counts_test}.go.

use std::cell::Cell;
use std::sync::LazyLock;

use super::super::super::{ClusterId, ClusterView, tests::arena};
use super::*;
use crate::layout_graph::Label;
use crate::limits::{CancelReason, Cancellation, WorkErrorKind};
use crate::node_shape::D2ShapeKind;

static ABDS: LazyLock<[SourceEdgeAbduction; 5]> = LazyLock::new(|| {
    [
        movement(9, [Some(8), Some(2), Some(0), Some(2)]),
        movement(8, [None, Some(9), Some(2), Some(0)]),
        movement(6, [Some(7), None, Some(0), Some(3)]),
        movement(1, [Some(6), Some(7), None, Some(3)]),
        movement(0, [Some(6), Some(9), Some(0), Some(2)]),
    ]
});

fn movement(edge: usize, [first, second, from, to]: [Option<usize>; 4]) -> SourceEdgeAbduction {
    SourceEdgeAbduction {
        identity: SourceEdgeAbduction::new_identity(),
        edge,
        original_from: first,
        original_to: second,
        current_from: from,
        current_to: to,
    }
}

pub(in crate::layout_graph::source_views::scoring) fn setup(
    case: usize,
) -> (GraphArena, usize, SourceEdgeLengthOptions<'static>) {
    let mut pairs = vec![
        [0, 2, 0],
        [0, 2, 1],
        [0, 2, 1],
        [2, 0, 1],
        [3, 0, 0],
        [3, 0, 1],
        [0, 3, 1],
        [4, 0, 1],
        [0, 5, 0],
        [0, 5, 1],
    ];
    if matches!(case, 8 | 9) {
        for i in 0..200 {
            pairs.push(if i % 5 == 0 {
                [0, 2 + i % 2, i % 2]
            } else {
                [2 + i % 2, 0, i % 3]
            });
        }
    }
    let mut graph = arena(
        10,
        &pairs.iter().map(|&[a, b, _]| [a, b]).collect::<Vec<_>>(),
    );
    let root = graph.root();
    graph.ordered_graph.nodes[2].parent = Some(1);
    graph.ordered_graph.nodes[4].id = 40;
    graph.ordered_graph.nodes[5].id = 5;
    graph.ordered_graph.nodes[9].id = 9;
    for (i, (edge, [_, _, labeled])) in graph.ordered_graph.edges.iter_mut().zip(pairs).enumerate()
    {
        edge.source_arrow = i % 3 == 0;
        edge.target_arrow = i % 3 != 0 || i % 5 == 0;
        if labeled > 0 {
            edge.label = Some(Label {
                text: "x".into(),
                width: 13.0,
                height: 8.0,
            });
        }
    }

    let mut node = 0;
    let mut options = SourceEdgeLengthOptions::POSITIONED;
    let mut cluster = |vessel, arrangement, abductions: &[SourceEdgeAbduction]| {
        let id = ClusterId(graph.cluster_records.len());
        graph.cluster_records.push(ClusterView {
            vessel: Some(vessel),
            arrangement,
            abductions: abductions.to_vec().into(),
            ..ClusterView::default()
        });
        graph.clusters_mut(root).insert(vessel, id);
    };
    match case {
        0 => (),
        1 => options.abductions = Some(ABDS.as_slice()),
        2 | 8 => {
            cluster(4, None, &ABDS[..3]);
            cluster(5, None, &ABDS[3..]);
        }
        3 => options.include_node_sizes = false,
        4 => {
            options.penalize_direction = false;
            graph.directions_mut(root).insert(None, Direction::Top);
        }
        5 => graph.node_state[0].source_shape = Some(D2ShapeKind::Table),
        6 => {
            cluster(0, Some(Arrangement::Row), ABDS.as_slice());
            graph.node_state[0].is_cluster_vessel = true;
        }
        7 => {
            cluster(0, Some(Arrangement::Column), &[]);
            graph.node_state[0].is_cluster_vessel = true;
            options.abductions = Some(&[]);
        }
        9 => {
            options.include_node_sizes = false;
            options.abductions = Some(ABDS.as_slice());
            graph.directions_mut(root).insert(None, Direction::Left);
        }
        10 => {
            node = 2;
            graph.directions_mut(root).insert(Some(1), Direction::Right);
        }
        11 => node = 6,
        _ => panic!("unknown fixture {case}"),
    }
    (graph, node, options)
}

#[test]
fn source_preparation_matches_ordered_go_endpoints_labels_direction_and_polling() {
    type Row = (usize, String, f64, usize, usize, String);
    let rows: Vec<Row> = serde_json::from_str(include_str!("fixtures.json")).unwrap();
    for (case, direction, factor, checks, degree, digest) in rows {
        let (graph, node, options) = setup(case);
        let count = Cell::new(0);
        let measure = || {
            count.set(count.get() + 1);
            None
        };
        let poll = ScoringPoll::deferred(Cancellation::Poll(&measure));
        let scratch = graph
            .source_prepare_node_score(node, options, &poll)
            .unwrap();
        let prepared = &scratch.prepared;
        assert_eq!(
            prepared.direction,
            match direction.as_str() {
                "" => None,
                "Top" => Some(0),
                "Right" => Some(2),
                "BottomRight" => Some(3),
                "Bottom" => Some(4),
                "Left" => Some(-2),
                _ => panic!("unknown Go direction {direction}"),
            },
            "case {case}"
        );
        assert_eq!(prepared.factor, factor, "case {case}");
        assert_eq!(count.get(), checks, "case {case}");
        assert_eq!(prepared.edges.len(), degree, "case {case}");
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for edge in &prepared.edges {
            for word in [
                u64::try_from(graph.ordered_graph.edges[edge.slot].id).unwrap(),
                edge.adjacent as u64,
                edge.replacements[0] as u64,
                edge.replacements[1] as u64,
                edge.labels as u64,
            ] {
                hash = (hash ^ word).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(format!("{hash:016x}"), digest, "case {case}");
        for stop in 1..=checks {
            count.set(0);
            let cancel = || {
                count.set(count.get() + 1);
                (count.get() >= stop).then_some(CancelReason::Cancelled)
            };
            let poll = ScoringPoll::deferred(Cancellation::Poll(&cancel));
            let Err(err) = graph.source_prepare_node_score(node, options, &poll) else {
                panic!("source preparation passed cancellation checkpoint {stop}")
            };
            assert_eq!(err.kind, WorkErrorKind::Cancelled(CancelReason::Cancelled));
            assert_eq!(count.get(), stop, "case {case}");
        }
    }
}

#[test]
fn source_labeled_pair_count_matches_the_original_map_and_reuses_rows() {
    for count in [0, 1, 5, 40, 64, 65, 100, 200] {
        let pairs = (0..count)
            .map(|i| {
                if i % 3 == 0 {
                    [1 + (i * 5) % 7, 0]
                } else {
                    [0, 1 + (i * 3) % 7]
                }
            })
            .collect::<Vec<_>>();
        let mut graph = arena(15, &pairs);
        for node in 1..=7 {
            graph.ordered_graph.nodes[node + 7].id = graph.ordered_graph.nodes[node].id;
        }
        let mut rows = Vec::new();
        let mut expected = HashMap::<_, usize>::new();
        for (slot, [from, to]) in pairs.into_iter().enumerate() {
            let adjacent = if from == 0 { to } else { from };
            let replacement = if slot % 5 == 0 {
                adjacent + 7
            } else {
                adjacent
            };
            rows.push(PreparedIncident {
                slot,
                adjacent,
                replacements: [0, replacement],
                labels: 0,
            });
            if slot % 4 != 3 {
                graph.ordered_graph.edges[slot].label = Some(Label {
                    text: "x".into(),
                    width: 5.0,
                    height: 5.0,
                });
                *expected
                    .entry(graph.ordered_graph.nodes[replacement].id)
                    .or_default() += 1;
            }
        }
        let n_labeled = expected.values().sum();
        for _ in 0..2 {
            graph.source_count_labeled_pairs(&mut rows, n_labeled, &mut HashMap::new());
            assert_eq!(rows.len(), count);
            for row in &rows {
                assert_eq!(
                    row.labels,
                    if row.slot % 4 == 3 {
                        0
                    } else {
                        expected[&graph.ordered_graph.nodes[row.replacements[1]].id]
                    },
                    "{count} edges, slot {}",
                    row.slot
                );
            }
        }
    }
}
