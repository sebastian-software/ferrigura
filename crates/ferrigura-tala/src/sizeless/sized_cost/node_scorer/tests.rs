// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length_scorer_test.go.

use std::cell::Cell;

use super::{EdgeCost, NodeEdgeLengthScorer, NodeScoreOptions, Work};
use crate::sizeless::FrameAbduction;
use crate::{Edge, Error, Graph, NodeGeometry};

const LABELED: u64 = 0x4086_7a7d_84f3_a298;
const UNLABELED: u64 = 0x4084_f27d_84f3_a298;

#[test]
fn prepared_node_scores_live_bodies_in_all_options() {
    let expected = [
        [
            0x4085_519c_bd18_3f78,
            0x408a_2947_3314_e204,
            0x40a2_e4e0_3365_21fc,
            0x406e_af32_e86a_50ec,
            0x4080_135c_a11b_beec,
        ],
        [
            0x4083_0ad7_bc01_366c,
            0x408c_c95e_8eef_e4c0,
            0x40a8_9a03_9493_824f,
            0x4060_e423_9e0d_5b44,
            0x4081_d021_060f_3184,
        ],
    ];
    for include_sizes in [false, true] {
        for penalize_direction in [false, true] {
            for abducted in [false, true] {
                let (mut positions, topology) = fixture(7, true, abducted);
                let options = NodeScoreOptions {
                    include_sizes,
                    enforce_gap: true,
                    penalize_direction,
                };
                let mut scorer = NodeEdgeLengthScorer::new(&topology, 0, options);
                for (index, (x, y)) in [
                    (0.0, 0.0),
                    (-90.0, 100.0),
                    (200.0, 300.0),
                    (20.0, 30.0),
                    (0.0, 0.0),
                ]
                .into_iter()
                .enumerate()
                {
                    let i = f64::from(u32::try_from(index).unwrap());
                    let origin = &mut positions[0];
                    (origin.x, origin.y, origin.width, origin.height) = (x, y, 10.0 + i, 15.0 + i);
                    (positions[1].x, positions[1].y) = (10.0 * i, 90.0 - 10.0 * i);
                    let mut direct = NodeEdgeLengthScorer::new(&topology, 0, options);
                    let actual = score(&mut scorer, &positions);
                    assert_eq!(actual, score(&mut direct, &positions));
                    assert_eq!(
                        actual,
                        expected[usize::from(include_sizes)][index],
                        "sizes={include_sizes}, direction={penalize_direction}, abducted={abducted}, step={index}"
                    );
                }
            }
        }
    }
}

#[test]
fn closing_prepared_node_scoring_releases_topology_and_setup() {
    let (positions, topology) = fixture(7, true, true);
    let options = NodeScoreOptions::sized(true);
    let mut scorer = NodeEdgeLengthScorer::new(&topology, 0, options);
    assert_eq!(score(&mut scorer, &positions), LABELED);
    assert!(scorer.prepared.is_some());
    scorer.close();
    scorer.close();
    assert!(scorer.source.is_none());
    assert!(scorer.prepared.is_none());
    assert_eq!(
        scorer.score(&positions, &mut Work::new(u64::MAX), None),
        Err(Error::InvalidGraph)
    );

    let (positions, edited_topology) = fixture(7, false, true);
    let mut fresh = NodeEdgeLengthScorer::new(&edited_topology, 0, options);
    let plain = edited_topology
        .score(0, &positions, &mut Work::new(u64::MAX))
        .unwrap();
    assert_eq!(score(&mut fresh, &positions), plain.to_bits());
    assert_eq!(plain.to_bits(), UNLABELED);
}

#[test]
fn cancelled_node_preparation_leaves_the_scorer_retryable() {
    let (positions, topology) = fixture(7, true, true);
    let mut scorer = NodeEdgeLengthScorer::new(&topology, 0, NodeScoreOptions::sized(true));
    let attempts = Cell::new(0);
    let cancel = || {
        let attempt = attempts.get() + 1;
        attempts.set(attempt);
        if attempt >= 3 {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    };
    let mut work = Work::new(u64::MAX);
    assert_eq!(
        scorer.score(&positions, &mut work, Some(&cancel)),
        Err(Error::Cancelled)
    );
    assert_eq!(attempts.get(), 3);
    assert!(scorer.prepared.is_none());
    assert_eq!(work.0.used(), 0);

    let direct = topology.score(0, &positions, &mut work).unwrap().to_bits();
    let retried = score(&mut scorer, &positions);
    assert_eq!(retried, direct);
    assert_eq!(retried, LABELED);
}

#[test]
fn prepared_node_scoring_replays_every_source_cancellation_point() {
    let (positions, topology) = fixture(129, true, true);
    let options = NodeScoreOptions::sized(true);
    let mut prepared = NodeEdgeLengthScorer::new(&topology, 0, options);
    let (complete, checks) = count_score(&mut prepared, &positions, usize::MAX);
    assert_eq!(complete, Ok(0x40db_a0d3_ec27_9d15));
    assert_eq!(checks, 477);
    assert_eq!(prepared.prep_checks, Some(213));
    for cancel_at in 1..=478 {
        let mut direct = NodeEdgeLengthScorer::new(&topology, 0, options);
        let got = count_score(&mut prepared, &positions, cancel_at);
        let want = count_score(&mut direct, &positions, cancel_at);
        assert_eq!(got, want, "cancel at {cancel_at}");
        let expected = if cancel_at <= checks {
            Err(Error::Cancelled)
        } else {
            complete
        };
        assert_eq!(got, (expected, cancel_at.min(checks)));
    }
}

fn count_score(
    scorer: &mut NodeEdgeLengthScorer<'_>,
    positions: &[NodeGeometry],
    cancel_at: usize,
) -> (Result<u64, Error>, usize) {
    let calls = Cell::new(0);
    let check = || {
        let now = calls.get() + 1;
        calls.set(now);
        if now >= cancel_at {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    };
    let score = scorer
        .score(positions, &mut Work::new(u64::MAX), Some(&check))
        .map(f64::to_bits);
    (score, calls.get())
}

fn score(scorer: &mut NodeEdgeLengthScorer<'_>, positions: &[NodeGeometry]) -> u64 {
    scorer
        .score(positions, &mut Work::new(u64::MAX), None)
        .unwrap()
        .to_bits()
}

fn fixture(edge_count: usize, labeled: bool, abductions: bool) -> (Vec<NodeGeometry>, EdgeCost) {
    let positions: Vec<_> = [
        (0.0, 0.0, 10.0, 10.0),
        (0.0, 100.0, 10.0, 10.0),
        (15.0, 50.0, 15.0, 20.0),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (x, y, width, height))| NodeGeometry {
        id: index.to_string(),
        x,
        y,
        width,
        height,
    })
    .collect();
    let graph = Graph {
        direction: None,
        nodes: Vec::new(),
        edges: (0..edge_count)
            .map(|index| Edge {
                id: index.to_string(),
                source: "0".into(),
                target: "1".into(),
                source_arrow: false,
                target_arrow: false,
                label: if labeled {
                    "edge".into()
                } else {
                    String::new()
                },
                label_width: if labeled { 28.0 } else { 0.0 },
                label_height: if labeled { 10.0 } else { 0.0 },
            })
            .collect(),
    };
    let mut topology = EdgeCost::new(&graph, &positions, 10.0, &[0, 1, 2]).unwrap();
    topology.turn_cost = 1.0;
    topology.set_global_proximity(vec![vec![2], vec![], vec![]], Vec::new());
    if abductions {
        let abductions = vec![
            FrameAbduction {
                from: 0,
                to: 1,
                original_from: None,
                original_to: None
            };
            edge_count
        ];
        topology.set_frames(&[1, 2, 3], &[], &abductions).unwrap();
    }
    (positions, topology)
}
