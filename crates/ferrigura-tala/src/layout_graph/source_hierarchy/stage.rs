// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline.go and internal/hierarchy/placement.go.

use super::super::source_views::{DetachNearsError, GraphArena, SnapshotError, ViewId};
use super::{Discovery, candidates, remove_isolated_memberships, scope::ComponentScope};
use crate::Error;
use crate::go_rand::GoRand;
use crate::limits::{Cancellation, WorkError, WorkGuard};

struct PlaceError(Error);

impl From<SnapshotError> for PlaceError {
    fn from(error: SnapshotError) -> Self {
        Self(error.into_layout_error())
    }
}

pub(super) fn preprocess<'a>(
    arena: &mut GraphArena,
    view: ViewId,
    discovery: &mut Discovery,
    random: &mut GoRand,
    cancellation: Cancellation<'a>,
    transactions: &mut WorkGuard<'a>,
    place_component: impl FnMut(
        &mut GraphArena,
        ViewId,
        &mut GoRand,
        Cancellation<'_>,
        &mut WorkGuard<'_>,
    ) -> Result<(), Error>,
) -> Result<(), Error> {
    let candidates = candidates(arena, view);
    discovery.assign_with_transaction_work(
        arena,
        view,
        None,
        &candidates,
        cancellation,
        Some(transactions),
    )?;
    place(
        arena,
        view,
        random,
        cancellation,
        Some(transactions),
        place_component,
    )?;
    remove_isolated_memberships(arena, view);
    Ok(())
}

pub(super) fn place<'a>(
    arena: &mut GraphArena,
    view: ViewId,
    random: &mut GoRand,
    cancellation: Cancellation<'a>,
    shared: Option<&mut WorkGuard<'a>>,
    mut place_component: impl FnMut(
        &mut GraphArena,
        ViewId,
        &mut GoRand,
        Cancellation<'_>,
        &mut WorkGuard<'_>,
    ) -> Result<(), Error>,
) -> Result<(), Error> {
    arena
        .validate_source_view(view, cancellation, "PlaceHierarchies")
        .map_err(|error| error.into_layout_error())?;
    if arena
        .containers(view)
        .get(&None)
        .is_some_and(|nodes| !nodes.is_empty())
    {
        let mut owned;
        let transactions = match shared {
            Some(work) => {
                work.check().map_err(WorkError::into_layout_error)?;
                work
            }
            None => {
                owned = WorkGuard::new(cancellation, "PlaceHierarchiesTransactions", 1_000_000_000)
                    .map_err(WorkError::into_layout_error)?;
                &mut owned
            }
        };
        arena
            .topology_transaction(view, transactions, |arena, transactions| {
                let mut nears = arena
                    .detach_placement_nears(view, cancellation)
                    .map_err(DetachNearsError::into_layout_error)
                    .map_err(PlaceError)?;
                let mut place = |arena: &mut GraphArena, component| {
                    place_component(arena, component, random, cancellation, transactions)
                };
                place_scope(arena, view, None, cancellation, &mut place).map_err(PlaceError)?;
                transactions
                    .finish()
                    .map_err(|error| PlaceError(error.into_layout_error()))?;
                nears.restore(arena);
                Ok(())
            })
            .map_err(|error: PlaceError| error.0)?;
    }
    Ok(())
}

pub(super) fn place_scope(
    arena: &mut GraphArena,
    source: ViewId,
    root: Option<usize>,
    cancellation: Cancellation<'_>,
    place_component: &mut impl FnMut(&mut GraphArena, ViewId) -> Result<(), Error>,
) -> Result<(), Error> {
    let (mut scope, children) = ComponentScope::open(arena, source, root);

    for child in children {
        let state = &scope.arena.node_state[child];
        if state.hierarchy.is_none() && state.is_container {
            place_scope(
                scope.arena,
                source,
                Some(child),
                cancellation,
                place_component,
            )?;
        }
    }
    for component in scope.split(true, cancellation)? {
        let first = scope.arena.view(component).nodes[0];
        if scope.arena.node_state[first].hierarchy.is_none() {
            continue;
        }
        scope.arena.compute_cell_size(component);
        scope.arena.set_node_owners(source, component);
        scope.abductions = scope
            .arena
            .restore_edge_abductions(component, &mut scope.abductions);
        place_component(scope.arena, component)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::Point;

    #[test]
    fn restores_previous_component_geometry_when_a_later_hierarchy_fails() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("testdata/assignment.json")).unwrap();
        let scope = cases
            .into_iter()
            .find(|case| case["name"] == "distinct-disconnected")
            .unwrap()["input"]["scope"]
            .clone();
        let mut arena =
            super::super::proof::fixture(serde_json::from_value(scope).unwrap()).unwrap();
        let root = arena.root();
        let original: Vec<_> = arena.node_state.iter().map(|node| node.top_left).collect();
        let mut discovery = Discovery::default();
        let mut random = GoRand::new(3);
        let mut work =
            WorkGuard::new(Cancellation::None, "PlaceHierarchiesTransactions", 10_000).unwrap();
        let mut calls = 0;
        let result = preprocess(
            &mut arena,
            root,
            &mut discovery,
            &mut random,
            Cancellation::None,
            &mut work,
            |arena, component, _, _, _| {
                calls += 1;
                let first = arena.view(component).nodes[0];
                arena.node_state[first].top_left = Some(Point { x: 40.0, y: 70.0 });
                if calls == 2 {
                    return Err(Error::InvalidGraph);
                }
                Ok(())
            },
        );
        assert_eq!(result, Err(Error::InvalidGraph));
        assert_eq!(calls, 2);
        for &slot in &arena.view(root).nodes {
            assert!(arena.node_state[slot].hierarchy.is_some());
            assert_eq!(arena.node_state[slot].top_left, original[slot]);
            assert_eq!(arena.node_state[slot].graph, Some(root));
        }
    }
}
