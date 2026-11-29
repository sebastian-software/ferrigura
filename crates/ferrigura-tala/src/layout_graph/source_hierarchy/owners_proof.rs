// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/atomicity_test.go.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, panic_any, resume_unwind};

use serde::Serialize;
use serde_json::json;

use super::{Discovery, PlacementOptions, candidates, place_nodes_in_hierarchy, stage};
use crate::Error;
use crate::go_rand::GoRand;
use crate::layout_graph::{
    source_trees::source_fixture,
    source_views::{GraphArena, HierarchyId, HierarchyView, ViewId},
};
use crate::limits::{CancelReason, Cancellation, WorkError, WorkGuard};

const TRANSACTION_WORK_LIMIT: i64 = 1_000_000_000;

#[derive(Clone, Copy)]
enum Scenario {
    Success,
    Cancel,
    Panic,
    AssignDescendant,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Capture {
    name: &'static str,
    outcome: &'static str,
    redirected: bool,
    before: [u8; 2],
    after: [u8; 2],
}

/// Observes source hierarchy owner restoration on the pinned atomicity cases.
/// # Errors
/// Returns an error if the fixture or setup stage cannot be built.
pub fn source_hierarchy_owner_checkpoints() -> Result<impl Serialize, Error> {
    [
        Scenario::Success,
        Scenario::Cancel,
        Scenario::Panic,
        Scenario::AssignDescendant,
    ]
    .into_iter()
    .map(run)
    .collect::<Result<Vec<_>, _>>()
}

fn fixture(descendant: bool) -> Result<(GraphArena, ViewId), Error> {
    let parent = descendant.then_some(1);
    let near_local = if descendant { vec![] } else { vec![2] };
    let near_external = if descendant { vec![] } else { vec![1] };
    let input = serde_json::from_value(json!({
        "nodes": [
            {"id":1,"fixed":false,"active":true,"ownsGraph":true,"table":false,"isContainer":descendant,
                "forceHierarchy":false,"nears":near_local,"width":10,"height":10},
            {"id":2,"parent":parent,"fixed":false,"active":false,"ownsGraph":false,"table":false,"isContainer":false,
                "forceHierarchy":false,"nears":near_external,"width":10,"height":10}
        ],
        "containers": if descendant { json!([[null,[1]],[1,[2]]]) } else { json!([[null,[1]]]) },
        "sequences":[], "edges":[], "rootHierarchy":false, "extractOnly":false,
    })).map_err(|_| Error::InvalidGraph)?;
    let mut arena = source_fixture(&input)?;
    let external = arena.new_view();
    arena.view_mut(external).nodes.push(1);
    arena.containers_mut(external).insert(None, vec![1]);
    arena.reset_active_node_owners(external);
    Ok((arena, external))
}

fn ownership(arena: &GraphArena, external: ViewId) -> [u8; 2] {
    [0, 1].map(|node| match arena.node_state[node].graph {
        Some(owner) if owner == arena.root() => 0,
        Some(owner) if owner == external => 1,
        Some(_) => 2,
        None => 3,
    })
}

#[derive(Debug)]
struct RedirectedOwnerPanic;

fn run(scenario: Scenario) -> Result<Capture, Error> {
    let (mut arena, external) = fixture(matches!(scenario, Scenario::AssignDescendant))?;
    let view = arena.root();
    let before = ownership(&arena, external);
    let mut random = GoRand::new(1);
    let redirected = Cell::new(false);
    let (name, outcome) = match scenario {
        Scenario::Success => {
            let mut work = WorkGuard::new(
                Cancellation::None,
                "PlaceHierarchiesTransactions",
                TRANSACTION_WORK_LIMIT,
            )
            .map_err(WorkError::into_layout_error)?;
            stage::place(
                &mut arena,
                view,
                &mut random,
                Cancellation::None,
                &mut work,
                place,
            )?;
            ("external-owner-success", "success")
        }
        Scenario::Cancel | Scenario::Panic => {
            arena.hierarchy_records.push(HierarchyView {
                levels: [(0, 0), (1, 0)].into(),
                ..HierarchyView::default()
            });
            for node in &mut arena.node_state {
                node.hierarchy = Some(HierarchyId(0));
            }
            let poll = || {
                if !redirected.get() {
                    return None;
                }
                if matches!(scenario, Scenario::Panic) {
                    panic_any(RedirectedOwnerPanic);
                }
                Some(CancelReason::Cancelled)
            };
            let cancellation = Cancellation::Poll(&poll);
            let mut work = WorkGuard::new(
                cancellation,
                "PlaceHierarchiesTransactions",
                TRANSACTION_WORK_LIMIT,
            )
            .map_err(WorkError::into_layout_error)?;
            let result = catch_unwind(AssertUnwindSafe(|| {
                stage::place_scope(
                    &mut arena,
                    view,
                    None,
                    cancellation,
                    &mut |arena, component| {
                        redirected.set(
                            arena.node_state[1].graph == Some(component) && component != external,
                        );
                        place(arena, component, &mut random, cancellation, &mut work)
                    },
                )
            }));
            match result {
                Ok(Err(Error::Cancelled)) => ("external-owner-cancel", "canceled"),
                Err(payload) if payload.is::<RedirectedOwnerPanic>() => {
                    ("external-owner-panic", "panic")
                }
                Err(payload) => resume_unwind(payload),
                Ok(result) => return result.and(Err(Error::InvalidGraph)),
            }
        }
        Scenario::AssignDescendant => {
            let eligible = candidates(&arena, view);
            Discovery::default().assign(&mut arena, view, None, &eligible, Cancellation::None)?;
            ("assign-descendant-owner", "success")
        }
    };
    Ok(Capture {
        name,
        outcome,
        redirected: redirected.get(),
        before,
        after: ownership(&arena, external),
    })
}

fn place(
    arena: &mut GraphArena,
    view: ViewId,
    random: &mut GoRand,
    cancellation: Cancellation<'_>,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    place_nodes_in_hierarchy(
        arena,
        view,
        random,
        cancellation,
        work,
        PlacementOptions::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_hierarchies_restores_external_near_owner_on_success() {
        let capture = run(Scenario::Success).unwrap();
        assert_eq!(capture.outcome, "success");
        assert_eq!(capture.before, [0, 1]);
        assert_eq!(capture.after, capture.before);
    }

    #[test]
    fn place_hierarchy_component_restores_external_near_owner_on_error() {
        assert_failure_restores_external(Scenario::Cancel, "canceled");
    }

    #[test]
    fn place_hierarchy_component_restores_external_near_owner_on_panic() {
        assert_failure_restores_external(Scenario::Panic, "panic");
    }

    fn assert_failure_restores_external(scenario: Scenario, outcome: &str) {
        let capture = run(scenario).unwrap();
        assert_eq!(capture.outcome, outcome);
        assert!(capture.redirected);
        assert_eq!(capture.before, [0, 1]);
        assert_eq!(capture.after, capture.before);
    }

    #[test]
    fn assign_restores_the_source_owner_for_a_container_descendant() {
        let capture = run(Scenario::AssignDescendant).unwrap();
        assert_eq!(capture.before, [0, 1]);
        assert_eq!(capture.after, [0, 0]);
    }
}
