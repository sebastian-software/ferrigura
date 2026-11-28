// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length_session.go.

use super::super::{PlacementOrder, tests::graph_with_bodies};
use super::{EdgeLengthSession, Error, Refinement, Work};

#[test]
fn live_score_session_matches_go_rebase_and_trial_crossings() {
    let (graph, bodies, order) = graph_with_bodies(
        &[
            (0.0, 0.0, 40.0, 40.0),
            (200.0, 200.0, 40.0, 40.0),
            (0.0, 200.0, 40.0, 40.0),
            (200.0, 0.0, 40.0, 40.0),
            (400.0, 20.0, 40.0, 40.0),
            (450.0, 90.0, 40.0, 40.0),
        ],
        &[(0, 1), (2, 3), (4, 5)],
    );
    let mut refinement = Refinement::new(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
    )
    .unwrap();
    // The pinned source fixture evaluates the graph once before opening
    // the incremental session, so both routing coefficients are live.
    refinement.score(&mut Work::new(u64::MAX)).unwrap();
    let mut session = EdgeLengthSession::new(&refinement);
    let mut session_work = Work::new(u64::MAX);
    let mut plain_work = Work::new(u64::MAX);
    for (step, (node, x, y, expected, count)) in [
        (5, 450.0, 90.0, 0x40a3_b733_71a5_f9c0, 1),
        (2, 300.0, 0.0, 0x4094_eda5_2005_d204, 0),
        (2, 0.0, 200.0, 0x40a3_b733_71a5_f9c0, 1),
        (4, 0.0, 120.0, 0x40a8_b827_7015_1eec, 3),
        (4, 400.0, 20.0, 0x40a3_b733_71a5_f9c0, 1),
        (4, 400.0, 20.0, 0x40a3_b733_71a5_f9c0, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let body = &mut refinement.nodes[node];
        (body.x, body.y) = (x, y);
        let (resumed, _, first_changed) = session.state(&refinement);
        let clean = refinement
            .edge_length_cache
            .key(refinement.edge_length_header(true), &refinement.nodes);
        assert_eq!(resumed, clean, "step {step}");
        assert_eq!(first_changed, [0, 2, 6, 4, 6, 6][step]);
        let score = if step.is_multiple_of(2) {
            session.score_base(&refinement, &mut session_work)
        } else {
            session.score_trial(&refinement, &mut session_work)
        }
        .unwrap();
        let crossings = session.crossings(&refinement, &mut session_work).unwrap();
        let plain = refinement.graph_score(&mut plain_work, true).unwrap();
        assert_eq!(
            (score.to_bits(), crossings),
            (expected, count),
            "step {step}"
        );
        assert_eq!(
            (score.to_bits(), crossings),
            (plain.edge_length.to_bits(), plain.crossings)
        );
        refinement.charge_crossings(&mut plain_work).unwrap();
        assert_eq!(session_work.0.used(), plain_work.0.used());
    }
    let base = session.base.as_ref().unwrap().hash;
    refinement.nodes[0].y += 7.0;
    assert_eq!(
        session.score_base(&refinement, &mut Work::new(0)),
        Err(Error::WorkLimit)
    );
    assert_eq!(session.base.as_ref().unwrap().hash, base);
}

#[test]
fn moving_or_resizing_nonincident_obstacles_invalidates_live_graph_terms() {
    let (graph, bodies, order) = graph_with_bodies(
        &[
            (0.0, 0.0, 40.0, 40.0),
            (0.0, 200.0, 40.0, 40.0),
            (600.0, 0.0, 40.0, 40.0),
            (600.0, 200.0, 40.0, 40.0),
            (1600.0, 100.0, 40.0, 40.0),
        ],
        &[(0, 1), (2, 3)],
    );
    let mut refinement = Refinement::new(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
    )
    .unwrap();
    // The pinned source fixture evaluates the graph once before opening
    // the incremental session, so both routing coefficients are live.
    refinement.score(&mut Work::new(u64::MAX)).unwrap();
    let mut session = EdgeLengthSession::new(&refinement);
    for (x, y, width, pinned) in [
        (1600.0, 100.0, 40.0, 640.0),
        (1500.0, 120.0, 40.0, 640.0),
        (0.0, 100.0, 40.0, 800.0),
        (600.0, 100.0, 40.0, 800.0),
        (600.0, 100.0, 10.0, 640.0),
        (1600.0, 100.0, 40.0, 640.0),
    ] {
        let node = &mut refinement.nodes[4];
        (node.x, node.y, node.width) = (x, y, width);
        let mut trial = Work::new(u64::MAX);
        let mut direct = Work::new(u64::MAX);
        assert_eq!(
            session.score_trial(&refinement, &mut trial).unwrap(),
            pinned
        );
        assert_eq!(session.score_base(&refinement, &mut trial).unwrap(), pinned);
        assert_eq!(session.crossings(&refinement, &mut trial).unwrap(), 0);
        assert_eq!(
            refinement
                .graph_score(&mut direct, true)
                .unwrap()
                .edge_length,
            pinned
        );
        assert_eq!(
            refinement
                .graph_score(&mut direct, true)
                .unwrap()
                .edge_length,
            pinned
        );
        assert_eq!(refinement.crossings(&mut direct).unwrap(), 0);
        assert_eq!(trial.0.used(), direct.0.used());
    }
}

#[test]
fn placement_memo_survives_sessions_and_preserves_the_source_graph_key() {
    use crate::Point;
    use crate::layout_graph::leaf_clusters::Arrangement;
    use crate::sizeless::sized_cost::clusters::ClusterLink;

    let (graph, bodies, order) = graph_with_bodies(
        &[(0.0, 0.0, 100.0, 400.0), (300.0, 150.0, 40.0, 40.0)],
        &[(0, 1)],
    );
    let mut refinement = Refinement::new(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
    )
    .unwrap();
    let mut member = ClusterLink {
        member: 3,
        vessel: 0,
        arrangement: Arrangement::Row,
        member_offset: Point { x: 0.0, y: 150.0 },
        member_width: 40.0,
        member_height: 40.0,
        other_external: None,
    };
    refinement.scorer.set_clusters(&[Some(member)]);
    let mut work = Work::new(u64::MAX);
    let baseline = {
        refinement.score(&mut work).unwrap();
        let mut session = EdgeLengthSession::new(&refinement);
        let baseline = session.score_base(&refinement, &mut work).unwrap();
        for x in [420.0, 440.0, 460.0] {
            refinement.nodes[1].x = x;
            session.score_base(&refinement, &mut work).unwrap();
        }
        baseline
    };

    refinement.nodes[1].x = bodies[1].x;
    let key = refinement
        .edge_length_cache
        .key(refinement.edge_length_header(true), &refinement.nodes);
    member.member_offset.y = 0.0;
    refinement.scorer.set_clusters(&[Some(member)]);
    assert_eq!(refinement.nodes, bodies);
    assert_eq!(
        refinement
            .edge_length_cache
            .key(refinement.edge_length_header(true), &refinement.nodes),
        key
    );
    let uncached = refinement.graph_score(&mut work, true).unwrap();
    assert_ne!(baseline, uncached.edge_length);
    assert_eq!(
        refinement.edge_length_cache.get(key).unwrap().value,
        baseline
    );

    for mode in [false, true] {
        let mut session = EdgeLengthSession::new(&refinement);
        let score = if mode {
            session.score_base(&refinement, &mut work)
        } else {
            session.score_trial(&refinement, &mut work)
        }
        .unwrap();
        assert_eq!(score, baseline);
        assert_eq!(
            session.score_trial(&refinement, &mut work).unwrap(),
            baseline
        );
    }
    assert_eq!(refinement.score(&mut work).unwrap(), baseline);

    let no_direction_key = refinement
        .edge_length_cache
        .key(refinement.edge_length_header(false), &refinement.nodes);
    assert_ne!(key, no_direction_key);
    assert!(refinement.edge_length_cache.get(no_direction_key).is_none());
    let score = refinement.score_with_direction(&mut work, false).unwrap();
    assert_eq!(
        refinement
            .edge_length_cache
            .get(no_direction_key)
            .unwrap()
            .value,
        score
    );
    assert_eq!(refinement.score(&mut work).unwrap(), baseline);
}

#[test]
fn graph_crossing_deltas_match_pinned_rebases_and_changes_on_both_edges() {
    let (graph, bodies, order) = graph_with_bodies(
        &[
            (0.0, 0.0, 40.0, 40.0),
            (200.0, 200.0, 40.0, 40.0),
            (0.0, 200.0, 40.0, 40.0),
            (200.0, 0.0, 40.0, 40.0),
            (400.0, 20.0, 40.0, 40.0),
            (450.0, 90.0, 40.0, 40.0),
            (1600.0, 900.0, 40.0, 40.0),
        ],
        &[(0, 1), (2, 3), (4, 5), (0, 3), (6, 6), (2, 3)],
    );
    let mut refinement = Refinement::new(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
    )
    .unwrap();
    // The pinned source fixture evaluates the graph once before opening
    // the incremental session, so both routing coefficients are live.
    refinement.score(&mut Work::new(u64::MAX)).unwrap();
    let mut session = EdgeLengthSession::new(&refinement);
    let mut work = Work::new(u64::MAX);
    let rebase = [
        (0, [160.0, 40.0, 80.0, 70.0]),
        (1, [20.0, 200.0, 20.0, 40.0]),
        (3, [380.0, 0.0, 40.0, 40.0]),
    ];
    let steps: [&[(usize, [f64; 4])]; 7] = [
        &[],
        &[(2, [300.0, 0.0, 40.0, 40.0]), (4, [0.0, 120.0, 40.0, 40.0])],
        &[(4, [0.0, 120.0, 40.0, 40.0])],
        &rebase,
        &rebase,
        &[(6, [2000.0, 1200.0, 100.0, 40.0])],
        &[],
    ];
    for (step, (changes, expected)) in steps.into_iter().zip([2, 1, 5, 2, 2, 2, 2]).enumerate() {
        refinement.nodes.clone_from(&bodies);
        for &(node, [x, y, width, height]) in changes {
            let body = &mut refinement.nodes[node];
            (body.x, body.y, body.width, body.height) = (x, y, width, height);
        }
        if step == 0 || step == 3 {
            session.score_base(&refinement, &mut work).unwrap();
        }
        let direct = refinement.crossings(&mut work).unwrap();
        let incremental = session.crossings(&refinement, &mut work).unwrap();
        assert_eq!((direct, incremental), (expected, expected), "step {step}");
    }
}

mod checked;
