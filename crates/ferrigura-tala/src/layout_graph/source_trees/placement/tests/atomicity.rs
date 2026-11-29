// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/atomicity_test.go.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{Direction, Error, Preprocessing, TreeId, whole};
use crate::layout_graph::Label;
use crate::limits::{CancelReason, Cancellation};

#[derive(Clone, Copy)]
enum Watch {
    Layout {
        leaf: usize,
        original: Option<Direction>,
    },
    Caption {
        edge: usize,
        percentage: f64,
    },
}

thread_local! {
    static WATCH: Cell<Option<Watch>> = const { Cell::new(None) };
    static CHANGED: Cell<bool> = const { Cell::new(false) };
}

struct ResetWatch;

impl Drop for ResetWatch {
    fn drop(&mut self) {
        WATCH.set(None);
        CHANGED.set(false);
    }
}

pub(in super::super) fn observe_layout_mutation(state: &Preprocessing<'_, '_, '_>, tree: TreeId) {
    let Some(Watch::Layout { leaf, original }) = WATCH.get() else {
        return;
    };
    let record = state.tree(tree);
    if record.node == leaf
        && record.orientation != original
        && state.arena.view(state.view).nodes.contains(&leaf)
        && state.arena.node_state[leaf]
            .top_left
            .is_some_and(|position| position.y > 0.0)
    {
        CHANGED.set(true);
    }
}

pub(in super::super) fn observe_label_mutation(edge: usize, percentage: f64) {
    if let Some(Watch::Caption {
        edge: watched,
        percentage: previous,
    }) = WATCH.get()
        && watched == edge
        && previous != percentage
    {
        CHANGED.set(true);
    }
}

#[test]
fn cancellations_in_the_tree_layout_kernel_restore_the_whole_call() {
    verify_layout_rollback(false);
}

#[test]
fn panics_in_the_tree_layout_kernel_restore_the_whole_call() {
    verify_layout_rollback(true);
}

fn verify_layout_rollback(panic_on_mutation: bool) {
    let mut arena = whole::original_branching_fixture(4);
    let view = arena.root();
    let leaf = 4;
    let original_tree = arena.node_to_tree(view).unwrap()[&leaf];
    assert!(!arena.view(view).nodes.contains(&leaf));
    let original = arena.tree_records[original_tree.0].orientation;
    let previous = whole::tree_snapshot(&arena);
    let storage = whole::route_storage(&arena);
    let _reset = ResetWatch;
    WATCH.set(Some(Watch::Layout { leaf, original }));
    let cancel = || {
        if CHANGED.get() {
            assert!(!panic_on_mutation, "deterministic tree placement probe");
            Some(CancelReason::Cancelled)
        } else {
            None
        }
    };
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        arena.place_source_trees(view, None, Cancellation::Poll(&cancel))
    }));
    if panic_on_mutation {
        assert_eq!(
            outcome.unwrap_err().downcast_ref::<&str>(),
            Some(&"deterministic tree placement probe")
        );
    } else {
        assert_eq!(outcome.unwrap(), Err(Error::Cancelled));
    }
    assert!(
        CHANGED.get(),
        "a real rank position changed after the tree was reconnected"
    );
    assert_eq!(whole::tree_snapshot(&arena), previous);
    assert_eq!(whole::route_storage(&arena), storage);
}

#[test]
fn cancellation_in_the_tree_caption_kernel_restores_the_whole_call() {
    let mut arena = whole::original_branching_fixture(1);
    let view = arena.root();
    let tree = arena.node_to_tree(view).unwrap()[&4];
    let edge = arena.tree_records[tree.0].sentinel_edge.unwrap();
    let authored = &mut arena.ordered_graph.edges[edge];
    authored.label = Some(Label {
        text: String::new(),
        width: 0.0,
        height: 0.0,
    });
    authored.min_height = 12.0;
    let percentage = arena
        .edge_labels
        .get(&edge)
        .map_or(0.0, |label| label.percentage);
    let previous = whole::tree_snapshot(&arena);
    let storage = whole::route_storage(&arena);
    let _reset = ResetWatch;
    WATCH.set(Some(Watch::Caption { edge, percentage }));
    let cancel = || CHANGED.get().then_some(CancelReason::Cancelled);
    assert_eq!(
        arena.place_source_trees(view, None, Cancellation::Poll(&cancel)),
        Err(Error::Cancelled)
    );
    assert!(
        CHANGED.get(),
        "the real caption percentage changed before cancellation"
    );
    assert_eq!(whole::tree_snapshot(&arena), previous);
    assert_eq!(whole::route_storage(&arena), storage);
}
