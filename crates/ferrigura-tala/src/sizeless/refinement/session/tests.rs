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
