// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/{resource,sequences_correctness}_test.go.

use super::{remembered_tests::fixture, *};

#[derive(Clone, Copy, PartialEq)]
pub(in crate::layout_graph::source_sequences::stage) enum Phase {
    Cleared,
    Installed,
    Traversal,
}

thread_local! {
    static CANCEL_AT: Cell<Option<Phase>> = const { Cell::new(None) };
    static OBSERVED: Cell<bool> = const { Cell::new(false) };
}

pub(in crate::layout_graph::source_sequences::stage) fn checkpoint(phase: Phase) {
    if CANCEL_AT.get() == Some(phase) {
        OBSERVED.set(true);
    }
}

fn cancel_at<T: std::fmt::Debug + PartialEq>(
    phase: Phase,
    expected_polls: usize,
    operation: impl FnOnce(Cancellation<'_>) -> Result<T, Error>,
) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            CANCEL_AT.set(None);
            OBSERVED.set(false);
        }
    }
    let _reset = Reset;
    CANCEL_AT.set(Some(phase));
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        OBSERVED.get().then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        operation(Cancellation::Poll(&cancel)),
        Err(Error::Cancelled)
    );
    assert!(OBSERVED.get());
    assert_eq!(polls.get(), expected_polls);
}

#[test]
fn add_sequences_mid_loop_cancellation_restores_remembered_topology() {
    let ids: Vec<_> = (1..=130).chain([1000]).collect();
    let mut arena = graph(&ids, &[], 10.0, 10.0);
    let root = arena.root();
    let vessel = 130;
    arena.view_mut(root).nodes.pop();
    arena.containers_mut(root).get_mut(&None).unwrap().pop();
    arena.node_state[vessel].graph = None;
    for (slot, node) in arena.node_state[..vessel].iter_mut().enumerate() {
        node.top_left = Some(Point {
            x: slot as f64 * 20.0,
            y: 0.0,
        });
    }
    let id = SequenceId(0);
    arena.node_state[0].sequence = Some(id);
    arena.sequence_records.push(SequenceView {
        vessel: Some(vessel),
        owner: Some(root),
        nodes: vec![0].into(),
        ..SequenceView::default()
    });
    arena.sequences_mut(root).insert(vessel, id);
    let alias = arena.new_view();
    arena.copy_entities_from(alias, root);
    let before = arena.view(root).nodes.clone();
    let mut random = GoRand::new(1);
    cancel_at(Phase::Cleared, 176, |cancellation| {
        add_sequences(&mut arena, root, &mut random, cancellation)
    });
    assert_eq!(arena.view(root).nodes, before);
    assert!(std::ptr::eq(arena.sequences(root), arena.sequences(alias)));
    assert_eq!(arena.sequences(root).get(&vessel), Some(&id));
    assert_eq!(arena.node_state[0].sequence, Some(id));
    assert_eq!(arena.sequence_records[id.0].nodes, [0]);
    assert_eq!(random.int63(), 5_577_006_791_947_779_410);
}

fn spare(values: &mut Vec<usize>, capacity: usize, sentinel: usize) {
    let live = values.len();
    let mut replacement = Vec::with_capacity(capacity);
    replacement.extend(values.iter().copied());
    replacement.resize(capacity, sentinel);
    replacement.truncate(live);
    *values = replacement;
}

fn exact_header(values: &Vec<usize>) -> (*const usize, usize, usize) {
    (values.as_ptr(), values.len(), values.capacity())
}

#[test]
fn add_sequences_late_cancellation_restores_exact_slice_aliases() {
    let mut arena = snapshot_steps();
    let root = arena.root();
    arena.ordered_graph.edges[0].id = 0;
    arena.node_state[0].top_left = Some(Point { x: 0.0, y: 0.0 });
    arena.node_state[1].top_left = Some(Point { x: 20.0, y: 0.0 });
    spare(&mut arena.view_mut(root).nodes, 5, 2);
    spare(&mut arena.view_mut(root).edges, 4, 1);
    spare(arena.containers_mut(root).get_mut(&None).unwrap(), 5, 2);
    for node in &mut arena.ordered_graph.nodes {
        spare(&mut node.incident_edges, 4, 1);
    }
    let alias = arena.new_view();
    arena.copy_entities_from(alias, root);
    let headers = |arena: &GraphArena| {
        [
            exact_header(&arena.view(root).nodes),
            exact_header(&arena.view(root).edges),
            exact_header(&arena.containers(root)[&None]),
            exact_header(&arena.ordered_graph.nodes[0].incident_edges),
            exact_header(&arena.ordered_graph.nodes[1].incident_edges),
        ]
    };
    let before = headers(&arena);
    let original = arena.ordered_graph.clone();
    let mut random = GoRand::new(1);

    cancel_at(Phase::Installed, 11, |cancellation| {
        add_sequences(&mut arena, root, &mut random, cancellation)
    });

    assert_eq!(headers(&arena), before);
    assert_eq!(arena.ordered_graph, original);
    assert_eq!(arena.view(root).nodes, [0, 1]);
    assert_eq!(arena.view(root).edges, [0]);
    assert!(std::ptr::eq(arena.sequences(root), arena.sequences(alias)));
    assert!(arena.sequences(root).is_empty());
    assert!(arena.node_state.iter().all(|node| node.sequence.is_none()));
    assert_eq!(random.int63(), 8_674_665_223_082_153_551);
}

#[test]
fn sequence_defining_edges_mid_container_traversal_cancellation() {
    let ids: Vec<_> = (1..=130).collect();
    let mut original = graph(&ids, &[], 10.0, 10.0);
    let root = original.root();
    for (slot, state) in original.node_state.iter_mut().enumerate() {
        state.is_container = true;
        state.top_left = Some(Point {
            x: slot as f64 * 20.0,
            y: 0.0,
        });
    }
    let mut result = fixture([20.0, 10.0]);
    let result_root = result.root();
    add_sequences(
        &mut result,
        result_root,
        &mut GoRand::new(1),
        Cancellation::None,
    )
    .unwrap();
    result.cleanup_source_groups(result_root).unwrap();
    let before = original.view(root).nodes.clone();
    let node_header = exact_header(&original.view(root).nodes);
    let containers = std::ptr::from_ref(original.containers(root));

    cancel_at(Phase::Traversal, 149, |cancellation| {
        sequence_defining_edges(&original, &result, cancellation)
    });

    assert_eq!(exact_header(&original.view(root).nodes), node_header);
    assert_eq!(original.view(root).nodes, before);
    assert_eq!(std::ptr::from_ref(original.containers(root)), containers);
    assert!(
        original
            .node_state
            .iter()
            .all(|state| state.graph == Some(root))
    );
}
