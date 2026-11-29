use std::cell::Cell;

use super::*;
use crate::Point;
use crate::layout_graph::{LayoutEdge, LayoutGraph};
use crate::limits::CancelReason;

fn graph(ids: &[i64], edges: &[[usize; 2]], width: f64, height: f64) -> GraphArena {
    let nodes = ids
        .iter()
        .enumerate()
        .map(|(slot, &id)| LayoutNode {
            id,
            input_index: slot,
            absolute_id: id.to_string(),
            parent: None,
            children: Vec::new(),
            incident_edges: edges
                .iter()
                .enumerate()
                .filter_map(|(edge, pair)| pair.contains(&slot).then_some(edge))
                .collect(),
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
    let edges = edges
        .iter()
        .enumerate()
        .map(|(slot, &[from, to])| LayoutEdge {
            id: i64::try_from(slot).unwrap() + 1,
            absolute_id: slot.to_string(),
            from,
            to,
            source_arrow: false,
            target_arrow: false,
            reversed_for_layout: false,
            min_width: 10.0,
            min_height: 10.0,
            label: None,
            is_curve: false,
            border_radius: None,
        })
        .collect();
    GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: (0..ids.len()).collect(),
        nodes,
        edges,
    })
}

#[test]
fn build_sequence_stays_unpositioned_until_steps_are_positioned() {
    let mut arena = graph(&[1, 2, 3], &[[0, 1], [1, 2]], 30.0, 30.0);
    let root = arena.root();
    let seq = build_sequence(&mut arena, root, None, 123, vec![0, 1, 2]);
    assert_eq!(arena.node_state[seq.vessel.unwrap()].top_left, None);
}

#[test]
fn build_sequence_uses_minimum_positioned_step_coordinates() {
    let mut arena = graph(&[1, 2, 3], &[[0, 1], [1, 2]], 30.0, 30.0);
    let root = arena.root();
    for (state, [x, y]) in
        arena
            .node_state
            .iter_mut()
            .zip([[10.0, 10.0], [50.0, 5.0], [30.0, 35.0]])
    {
        state.top_left = Some(Point { x, y });
    }
    let seq = build_sequence(&mut arena, root, None, 123, vec![0, 1, 2]);
    assert_eq!(
        arena.node_state[seq.vessel.unwrap()].top_left,
        Some(Point { x: 10.0, y: 5.0 })
    );
}

#[test]
fn build_sequence_uses_remembered_steps_without_defining_edges() {
    let mut arena = graph(&[1, 2], &[[0, 1]], 40.0, 30.0);
    let root = arena.root();
    build_sequence(&mut arena, root, None, 3, vec![0, 1]);
    assert!(arena.ordered_graph.nodes[0].incident_edges.is_empty());
    assert!(arena.ordered_graph.nodes[1].incident_edges.is_empty());
    let rebuilt = build_sequence(&mut arena, root, None, 4, vec![0, 1]);
    assert_eq!(rebuilt.nodes, [0, 1]);
}

#[test]
fn abduct_sequence_edges_retains_graph_and_original_endpoint_order() {
    let mut arena = graph(
        &[1, 2, 3, 4, 5, 6],
        &[[3, 4], [2, 4], [3, 0], [0, 2]],
        100.0,
        60.0,
    );
    let root = arena.root();
    arena.view_mut(root).edges.truncate(1);
    for step in [0, 1, 2] {
        arena.ordered_graph.nodes[step].incident_edges.clear();
    }
    assert!(abduct_edges(&mut arena, root, 5, &[0, 1, 2]).is_empty());
    arena.view_mut(root).edges.extend([1, 2, 3]);
    arena.ordered_graph.nodes[0].incident_edges = vec![2, 3];
    arena.ordered_graph.nodes[2].incident_edges = vec![1, 3];
    let abductions = abduct_edges(&mut arena, root, 5, &[0, 1, 2]);
    assert_eq!(abductions.len(), 2);
    assert_eq!(
        (abductions[0].edge, abductions[0].original_from),
        (1, Some(2))
    );
    assert_eq!(
        (abductions[1].edge, abductions[1].original_to),
        (2, Some(0))
    );
    let pairs: Vec<_> = arena
        .ordered_graph
        .edges
        .iter()
        .map(|edge| [edge.from, edge.to])
        .collect();
    assert_eq!(pairs, [[3, 4], [5, 4], [3, 5], [0, 2]]);
}

#[test]
fn add_sequences_reserves_an_ordinary_id_without_drawing_again() {
    let mut probe = GoRand::new(19);
    let colliding_id = i64::try_from(probe.int63()).unwrap();
    let mut arena = graph(&[colliding_id, 1, 2], &[[1, 2]], 40.0, 30.0);
    let root = arena.root();
    for node in [1, 2] {
        arena.node_state[node].is_sequence_step = true;
    }
    let mut random = GoRand::new(19);
    add_sequences(&mut arena, root, &mut random, Cancellation::None).unwrap();
    assert_eq!(arena.sequences(root).len(), 1);
    let vessel = *arena.sequences(root).keys().next().unwrap();
    assert_eq!(arena.ordered_graph.nodes[vessel].id, colliding_id + 1);
    assert_eq!(random.int63(), probe.int63());
    assert!(serde_json::to_string(&arena.ordered_graph).is_ok());
}

fn snapshot_steps() -> GraphArena {
    let mut arena = graph(&[1, 2], &[[0, 1]], 20.0, 10.0);
    for node in &mut arena.node_state {
        node.is_sequence_step = true;
    }
    arena
}

#[test]
fn add_sequences_snapshot_cancellation_precedes_mutation() {
    let mut arena = snapshot_steps();
    let root = arena.root();
    let validation_polls = Cell::new(0);
    let count_validation = || {
        validation_polls.set(validation_polls.get() + 1);
        None
    };
    arena
        .validate_source_view(root, Cancellation::Poll(&count_validation), "AddSequences")
        .unwrap();
    assert_eq!(validation_polls.get(), 7);

    let sequence_table = std::ptr::from_ref(arena.sequences(root));
    let polls = Cell::new(0);
    let stop_at = validation_polls.get() + 2;
    let cancel_during_snapshot = || {
        polls.set(polls.get() + 1);
        (polls.get() >= stop_at).then_some(CancelReason::Cancelled)
    };
    let mut random = GoRand::new(1);
    assert_eq!(
        add_sequences(
            &mut arena,
            root,
            &mut random,
            Cancellation::Poll(&cancel_during_snapshot)
        ),
        Err(Error::Cancelled)
    );
    assert_eq!(polls.get(), stop_at);
    assert_eq!(std::ptr::from_ref(arena.sequences(root)), sequence_table);
    assert!(arena.sequences(root).is_empty());
    assert_eq!(random.int63(), 5_577_006_791_947_779_410);
}

#[test]
fn add_sequences_cancellation_polls_and_random_draws_match_source() {
    // The pinned observer records seven validation checks, then three guard
    // and snapshot checks. The last one sees the installed sequence.
    for stop_at in 0..=11 {
        let mut arena = snapshot_steps();
        let root = arena.root();
        let shared = arena.new_view();
        arena.copy_entities_from(shared, root);
        arena.node_state[0].top_left = Some(Point { x: 0.0, y: 0.0 });
        arena.node_state[1].top_left = Some(Point { x: 20.0, y: 0.0 });
        let graph = arena.ordered_graph.clone();
        let nodes = arena.view(root).nodes.as_ptr();
        let edges = arena.view(root).edges.as_ptr();
        let container_row = arena.containers(root)[&None].as_ptr();
        let incidence = [
            arena.ordered_graph.nodes[0].incident_edges.as_ptr(),
            arena.ordered_graph.nodes[1].incident_edges.as_ptr(),
        ];
        let polls = Cell::new(0);
        let cancel = || {
            polls.set(polls.get() + 1);
            (stop_at > 0 && polls.get() >= stop_at).then_some(CancelReason::Cancelled)
        };
        let mut random = GoRand::new(1);
        let result = add_sequences(&mut arena, root, &mut random, Cancellation::Poll(&cancel));
        if stop_at == 0 {
            assert_eq!(result, Ok(()));
            assert_eq!(polls.get(), 11);
            assert_eq!(arena.sequences(root).len(), 1);
        } else {
            assert_eq!(result, Err(Error::Cancelled));
            assert_eq!(polls.get(), stop_at);
            assert_eq!(arena.ordered_graph, graph);
            assert_eq!(arena.view(root).nodes.as_ptr(), nodes);
            assert_eq!(arena.view(root).edges.as_ptr(), edges);
            assert_eq!(arena.containers(root)[&None].as_ptr(), container_row);
            assert_eq!(arena.containers(shared)[&None].as_ptr(), container_row);
            assert_eq!(
                arena.ordered_graph.nodes[0].incident_edges.as_ptr(),
                incidence[0]
            );
            assert_eq!(
                arena.ordered_graph.nodes[1].incident_edges.as_ptr(),
                incidence[1]
            );
            assert!(arena.sequences(root).is_empty());
            assert!(arena.sequence_records.is_empty());
            assert!(arena.node_state.iter().all(|node| node.sequence.is_none()));
        }
        let expected = if stop_at == 0 || stop_at == 11 {
            8_674_665_223_082_153_551
        } else {
            5_577_006_791_947_779_410
        };
        assert_eq!(random.int63(), expected, "poll {stop_at}");
    }
}

#[path = "remembered_tests.rs"]
mod remembered_tests;

#[path = "guard_tests.rs"]
pub(super) mod guard_tests;
