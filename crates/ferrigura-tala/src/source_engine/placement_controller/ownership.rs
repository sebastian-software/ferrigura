// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/place_ownership_test.go.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::value::RawValue;

use super::{
    Cancellation, Error, GraphArena, ViewId, VisitError, WorkGuard, place, visit_child_views,
};
use crate::layout_graph::LayoutGraph;
use crate::layout_graph::source_views::SnapshotError;
use crate::limits::{CancelReason, WorkError, WorkErrorKind};
use crate::source_engine::pipeline::MAX_TRANSACTION_WORK;

#[derive(Deserialize)]
struct SourceFixture<'a> {
    #[serde(borrow)]
    graph: &'a RawValue,
    owners: [i64; 4],
    probe: i64,
}

struct Fixture {
    arena: GraphArena,
    root: ViewId,
    probe: usize,
    owners: [(usize, ViewId); 4],
    ordinary: usize,
    prior: usize,
    prior_storage: *const usize,
}

impl Fixture {
    fn new() -> Self {
        let fixture: SourceFixture<'_> =
            serde_json::from_str(include_str!("ownership.json")).unwrap();
        let mut arena = GraphArena::from_layout_graph(LayoutGraph {
            direction: None,
            roots: Vec::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
        });
        GraphArena::unmarshal_source_graph(
            fixture.graph.get().as_bytes(),
            Some(&mut arena),
            Some(Cancellation::None),
        )
        .unwrap();
        let root = arena.root();
        let slot = |id| {
            arena
                .ordered_graph
                .nodes
                .iter()
                .position(|node| node.id == id)
                .unwrap()
        };
        let [vessel, first, second, ordinary] = fixture.owners.map(slot);
        let probe = slot(fixture.probe);
        assert_eq!(probe, first);
        assert_eq!(arena.view(root).nodes, [vessel, ordinary]);
        assert_eq!(
            arena.cluster_records[arena.clusters(root)[&vessel].0].nodes,
            [first, second]
        );
        let prior = arena.install_prior_common_uncle_table(root, ordinary, vec![vessel]);
        let prior_storage = arena
            .common_uncle_siblings(root, ordinary)
            .unwrap()
            .as_ptr();
        let owners = [vessel, first, second, ordinary].map(|node| {
            let owner = arena.new_view();
            arena.copy_entities_from(owner, root);
            arena.node_state[node].graph = Some(owner);
            (node, owner)
        });
        Self {
            arena,
            root,
            probe,
            owners,
            ordinary,
            prior,
            prior_storage,
        }
    }

    fn place(&mut self, cancellation: Cancellation<'_>) -> Result<(), Error> {
        let mut work = WorkGuard::new(
            Cancellation::None,
            "PlacementTransactions",
            MAX_TRANSACTION_WORK,
        )
        .unwrap();
        place(&mut self.arena, self.root, 1, None, cancellation, &mut work)
    }

    fn require_original_owners(&self) {
        for (node, owner) in self.owners {
            assert_eq!(self.arena.node_state[node].graph, Some(owner));
        }
        assert_eq!(
            self.arena.common_uncle_table_handle(self.root),
            Some(self.prior)
        );
        assert_eq!(
            self.arena
                .common_uncle_siblings(self.root, self.ordinary)
                .unwrap()
                .as_ptr(),
            self.prior_storage
        );
    }

    fn watch(&self) -> ResetWatch {
        WATCH.set(Some((
            self.probe,
            self.arena.node_state[self.probe].graph.unwrap(),
        )));
        ResetWatch
    }
}

thread_local! {
    static WATCH: Cell<Option<(usize, ViewId)>> = const { Cell::new(None) };
    static REWRITTEN: Cell<bool> = const { Cell::new(false) };
}

struct ResetWatch;

impl Drop for ResetWatch {
    fn drop(&mut self) {
        WATCH.set(None);
        REWRITTEN.set(false);
    }
}

pub(super) fn observe_owner(arena: &GraphArena) {
    if let Some((node, owner)) = WATCH.get()
        && arena.node_state[node].graph != Some(owner)
    {
        REWRITTEN.set(true);
    }
}

#[test]
fn cancellation_after_placement_owner_rewrite_restores_the_exact_prior_owners() {
    let mut fixture = Fixture::new();
    let _watch = fixture.watch();
    let cancel = || REWRITTEN.get().then_some(CancelReason::Cancelled);
    assert_eq!(
        fixture.place(Cancellation::Poll(&cancel)),
        Err(Error::Cancelled)
    );
    assert!(REWRITTEN.get());
    fixture.require_original_owners();
}

#[test]
fn panic_after_placement_owner_rewrite_restores_prior_owners_and_payload() {
    let mut fixture = Fixture::new();
    let _watch = fixture.watch();
    let marker = Arc::new("placement owner rewrite");
    let cancel = || {
        if REWRITTEN.get() {
            panic_any(Arc::clone(&marker));
        }
        None
    };
    let panic = catch_unwind(AssertUnwindSafe(|| {
        fixture.place(Cancellation::Poll(&cancel))
    }))
    .unwrap_err();
    assert!(Arc::ptr_eq(
        panic.downcast_ref::<Arc<&str>>().unwrap(),
        &marker
    ));
    assert!(REWRITTEN.get());
    fixture.require_original_owners();
}

#[test]
fn cancelled_placement_owner_snapshot_preserves_prior_state() {
    let mut fixture = Fixture::new();
    let cancel = || Some(CancelReason::Cancelled);
    let cancellation = Cancellation::Poll(&cancel);
    assert_eq!(fixture.place(cancellation), Err(Error::Cancelled));
    fixture.require_original_owners();

    let error = visit_child_views(
        &mut fixture.arena,
        fixture.root,
        cancellation,
        |_, _, _| panic!("snapshot cancellation must precede view observation"),
        |_, _, _| panic!("snapshot cancellation must precede placement"),
    );
    assert!(matches!(
        error,
        Err(VisitError::Ownership(SnapshotError::Work(WorkError {
            location: "NodeGraphOwnershipSnapshot",
            kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
        })))
    ));
    fixture.require_original_owners();
}

#[test]
fn successful_placement_commits_the_final_graph_owner_for_all_members() {
    let mut fixture = Fixture::new();
    fixture.place(Cancellation::None).unwrap();
    for (node, _) in fixture.owners {
        assert_eq!(fixture.arena.node_state[node].graph, Some(fixture.root));
    }
    assert_eq!(fixture.arena.common_uncle_table_handle(fixture.root), None);
}
