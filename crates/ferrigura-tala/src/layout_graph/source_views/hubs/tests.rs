// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/proximity/{proximity,hubs_cancellation}_test.go.

use std::cell::Cell;

use super::super::tests::arena;
use super::super::{ClusterId, ClusterView, SequenceId, SequenceView};
use super::*;
use crate::fast_hash::FastHashMap;
use crate::limits::{CancelReason, WorkErrorKind};

#[test]
fn add_hubs_finds_leaf_spokes_in_same_container() {
    let mut graph = arena(4, &[[0, 1], [0, 2], [2, 3]]);
    let root = graph.root();
    graph.add_hubs(root, Cancellation::None).unwrap();
    assert_eq!(graph.hubs(root)[&0], [1]);
}

fn isolated() -> GraphArena {
    let mut graph = arena(130, &[]);
    graph.containers_mut(graph.root()).clear(); // Go AddNodeUnchecked.
    graph
}

#[test]
fn add_hubs_cancellation_leaves_the_original_shared_map() {
    let mut graph = isolated();
    let root = graph.root();
    let before = graph.view(root).entities.hubs;
    graph.tables.hubs.get_mut(before).insert(0, vec![1].into());

    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() > 1).then_some(CancelReason::Cancelled)
    };
    let error = graph
        .add_hubs(root, Cancellation::Poll(&cancel))
        .unwrap_err();
    assert_eq!(
        error,
        AddHubsError::Preflight(PreflightError::Work(WorkError {
            location: "AddHubs",
            kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
        }))
    );
    assert_eq!(polls.get(), 2);
    assert_eq!(graph.view(root).entities.hubs, before);
    assert_eq!(
        graph.hubs(root),
        &FastHashMap::from_iter([(0, vec![1].into())])
    );
}

#[test]
fn add_hubs_preserves_incidence_order_and_rebinds_just_the_receiving_view() {
    let mut graph = arena(5, &[[0, 2], [1, 0], [0, 3], [3, 4]]);
    let root = graph.root();
    let before = graph.view(root).entities.hubs;
    graph.tables.hubs.get_mut(before).insert(2, vec![1].into());
    let peer = graph.new_view();
    graph.copy_entities_from(peer, root);
    graph.add_hubs(root, Cancellation::None).unwrap();
    assert_eq!(
        graph.hubs(root),
        &FastHashMap::from_iter([(0, vec![2, 1].into()), (3, vec![4].into())])
    );
    assert_eq!(
        graph.hubs(peer),
        &FastHashMap::from_iter([(2, vec![1].into())])
    );
    assert_ne!(graph.view(root).entities.hubs, before);
    assert_eq!(graph.view(peer).entities.hubs, before);
}

#[test]
fn add_hubs_resolves_active_group_containers_before_the_raw_parent() {
    for (cluster, sequence, expected_hub) in [
        (None, None, false),
        (Some((6, true)), None, true),
        (None, Some((6, true)), true),
        (Some((7, false)), Some((6, true)), true),
        (Some((7, true)), Some((6, true)), false),
        (None, Some((6, false)), false),
    ] {
        let mut graph = arena(8, &[[2, 3], [2, 4], [4, 5]]);
        let root = graph.root();
        let entities = graph.view(root).entities;
        let containers = graph.containers_mut(root);
        *containers = [
            (None, vec![0, 1]),
            (Some(0), vec![3, 7]),
            (Some(1), vec![2, 4, 5, 6]),
        ]
        .into_iter()
        .collect();
        for (slot, parent) in [(2, 1), (3, 0), (4, 1), (5, 1), (6, 1), (7, 0)] {
            graph.ordered_graph.nodes[slot].parent = Some(parent);
        }
        graph.node_state[0].is_container = true;
        graph.node_state[1].is_container = true;
        if let Some((vessel, active)) = cluster {
            graph.cluster_records.push(ClusterView {
                vessel: Some(vessel),
                nodes: vec![3].into(),
                abductions: Default::default(),
                arrangement: None,
                ..ClusterView::default()
            });
            graph
                .tables
                .clusters
                .get_mut(entities.clusters)
                .insert(vessel, ClusterId(0));
            graph.node_state[3].cluster = Some(ClusterId(0));
            graph.node_state[vessel].graph = active.then_some(root);
        }
        if let Some((vessel, active)) = sequence {
            graph.sequence_records.push(SequenceView {
                vessel: Some(vessel),
                nodes: vec![3].into(),
                owner: Some(root),
                ..SequenceView::default()
            });
            graph.sequences_mut(root).insert(vessel, SequenceId(0));
            graph.node_state[3].sequence = Some(SequenceId(0));
            graph.node_state[vessel].graph = active.then_some(root);
        }
        graph.add_hubs(root, Cancellation::None).unwrap();
        let mut expected = FastHashMap::from_iter([(4, vec![5].into())]);
        if expected_hub {
            expected.insert(2, vec![3].into());
        }
        assert_eq!(
            graph.hubs(root),
            &expected,
            "cluster {cluster:?}, sequence {sequence:?}"
        );
    }
}

#[test]
fn add_hubs_preserves_map_through_every_stage_poll_and_exact_work_ceiling() {
    // Live source observer with the 130-node original cancellation fixture.
    for extra in 0..=5 {
        let mut graph = isolated();
        let root = graph.root();
        let before = graph.view(root).entities.hubs;
        graph.tables.hubs.get_mut(before).insert(0, vec![1].into());
        let checks = Cell::new(0);
        let count = || {
            checks.set(checks.get() + 1);
            None
        };
        graph
            .validate_source_view(root, Cancellation::Poll(&count), "AddHubs")
            .unwrap();
        let preflight = checks.get();
        assert_eq!(preflight, 143);
        checks.set(0);
        let cancellation = || {
            checks.set(checks.get() + 1);
            (extra != 0 && checks.get() == preflight + extra).then_some(CancelReason::Cancelled)
        };
        let outcome = graph.add_hubs(root, Cancellation::Poll(&cancellation));
        let cancels = (1..=4).contains(&extra);
        assert_eq!(outcome.is_err(), cancels);
        assert_eq!(checks.get(), preflight + if cancels { extra } else { 4 });
        if !cancels {
            assert!(graph.hubs(root).is_empty());
            assert_ne!(graph.view(root).entities.hubs, before);
        } else {
            assert_eq!(
                outcome,
                Err(AddHubsError::Work(WorkError {
                    location: "AddHubs",
                    kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
                }))
            );
            assert_eq!(graph.view(root).entities.hubs, before);
            assert_eq!(
                graph.hubs(root),
                &FastHashMap::from_iter([(0, vec![1].into())])
            );
        }
    }

    let mut graph = arena(5, &[[0, 2], [1, 0], [0, 3], [3, 4]]);
    let root = graph.root();
    let before = graph.view(root).entities.hubs;
    // One step per node and per occurrence in the ordered incidence lists.
    for limit in 0..=13 {
        let mut guard = WorkGuard::new(Cancellation::None, "AddHubs", limit).unwrap();
        let outcome = graph.add_hubs_guarded(root, &mut guard);
        if limit == 13 {
            assert_eq!(outcome, Ok(()));
            assert_eq!(guard.used(), 13);
            assert_ne!(graph.view(root).entities.hubs, before);
        } else {
            assert_eq!(
                outcome,
                Err(WorkError {
                    location: "AddHubs",
                    kind: WorkErrorKind::Limit(limit),
                })
            );
            assert_eq!(guard.used(), limit + 1);
            assert_eq!(graph.view(root).entities.hubs, before);
        }
    }
}
