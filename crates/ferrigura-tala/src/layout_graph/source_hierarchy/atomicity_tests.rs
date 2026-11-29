// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{atomicity,discovery_correctness}_test.go.

use std::cell::Cell;

use serde_json::{Value, json};

use super::{Discovery, owners_proof::place, stage};
use crate::go_rand::GoRand;
use crate::layout_graph::source_trees::source_fixture;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::limits::{CancelReason, Cancellation};
use crate::{Error, Point};

thread_local! {
    static WATCH: Cell<Option<fn(&GraphArena) -> bool>> = const { Cell::new(None) };
    static MUTATED: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn checkpoint(arena: &GraphArena) {
    if WATCH.get().is_some_and(|predicate| predicate(arena)) {
        MUTATED.set(true);
    }
}

fn cancel_after(
    predicate: fn(&GraphArena) -> bool,
    operation: impl FnOnce(Cancellation<'_>) -> Result<(), Error>,
) -> usize {
    struct ResetWatch;
    impl Drop for ResetWatch {
        fn drop(&mut self) {
            WATCH.set(None);
            MUTATED.set(false);
        }
    }
    let _reset = ResetWatch;
    WATCH.set(Some(predicate));
    let polls = Cell::new(0);
    let poll = || {
        polls.set(polls.get() + 1);
        MUTATED.get().then_some(CancelReason::Cancelled)
    };
    assert_eq!(operation(Cancellation::Poll(&poll)), Err(Error::Cancelled));
    assert!(
        MUTATED.get(),
        "the cancellation must follow a real mutation"
    );
    polls.get()
}

fn fixture(forced: bool) -> GraphArena {
    let ids = if forced {
        [10, 11, 12, 20, 21, 22]
    } else {
        [1, 2, 3, 4, 5, 6]
    };
    let links: &[[i64; 2]] = if forced {
        &[[10, 11], [11, 12], [20, 21], [21, 22]]
    } else {
        &[[1, 3], [1, 4], [2, 4], [3, 5], [4, 6]]
    };
    let nodes: Vec<Value> = ids.iter().map(|id| {
        let size = if forced { 20 } else { 10 };
        json!({"id":id,"fixed":false,"active":true,"ownsGraph":true,"table":false,"isContainer":false,
            "forceHierarchy":false,"nears":[],"width":size,"height":size,
            "topLeft":forced.then(|| initial_position(*id))})
    }).collect();
    let edges: Vec<Value> = links
        .iter()
        .map(|[from, to]| json!({"id":0,"from":from,"to":to,"arrows":["none", "triangle"]}))
        .collect();
    let input = serde_json::from_value(json!({
        "nodes":nodes,"edges":edges,"containers":[[null,ids]],"sequences":[],
        "rootHierarchy":forced,"extractOnly":false,
    }))
    .unwrap();
    source_fixture(&input).unwrap()
}

fn initial_position(id: i64) -> Point {
    let base = id / 10;
    Point {
        x: (base * 100 + (id % 10) * 30) as f64,
        y: (base * 10) as f64,
    }
}

fn assign(arena: &mut GraphArena, cancellation: Cancellation<'_>) -> Result<(), Error> {
    let view = arena.root();
    let eligible = super::candidates(arena, view);
    Discovery::default().assign(arena, view, None, &eligible, cancellation)
}

#[derive(Debug, PartialEq)]
struct Topology {
    owners: Vec<Option<ViewId>>,
    adjacency: Vec<Vec<usize>>,
    endpoints: Vec<[usize; 2]>,
}

fn topology(arena: &GraphArena) -> Topology {
    Topology {
        owners: arena.node_state.iter().map(|node| node.graph).collect(),
        adjacency: arena
            .ordered_graph
            .nodes
            .iter()
            .map(|node| node.incident_edges.clone())
            .collect(),
        endpoints: arena
            .ordered_graph
            .edges
            .iter()
            .map(|edge| [edge.from, edge.to])
            .collect(),
    }
}

#[test]
fn assign_node_hierarchy_late_cancellation_rolls_back_all_components() {
    let mut arena = fixture(true);
    let before = topology(&arena);
    let polls = cancel_after(
        |arena| {
            let counts = arena
                .node_state
                .chunks_exact(3)
                .map(|component| {
                    component
                        .iter()
                        .filter(|node| node.hierarchy.is_some())
                        .count()
                })
                .collect::<Vec<_>>();
            counts == [0, 3] || counts == [3, 0]
        },
        |cancellation| assign(&mut arena, cancellation),
    );
    assert_eq!(topology(&arena), before);
    assert!(arena.node_state.iter().all(|node| node.hierarchy.is_none()));
    assert!(arena.hierarchy_records.is_empty());
    assert_eq!(polls, 40);
}

#[test]
fn assign_node_hierarchy_recompute_rollback_restores_membership() {
    let mut arena = fixture(false);
    assign(&mut arena, Cancellation::None).unwrap();
    let previous = arena.node_state[0].hierarchy.unwrap();
    let levels = arena.hierarchy_records[previous.0].levels.clone();
    assert_eq!(levels.len(), 6);
    let before = topology(&arena);
    let polls = cancel_after(
        |arena| {
            arena
                .hierarchy_records
                .first()
                .is_some_and(|old| old.levels.len() < 6)
        },
        |cancellation| assign(&mut arena, cancellation),
    );
    assert_eq!(topology(&arena), before);
    assert_eq!(arena.hierarchy_records[previous.0].levels, levels);
    assert!(
        arena
            .node_state
            .iter()
            .all(|node| node.hierarchy == Some(previous))
    );
    assert_eq!(polls, 17);
}

#[test]
fn place_hierarchies_late_cancellation_rolls_back_geometry_routes_and_topology() {
    let mut arena = fixture(true);
    let view = arena.root();
    assign(&mut arena, Cancellation::None).unwrap();
    for (slot, (record, state)) in arena
        .ordered_graph
        .nodes
        .iter()
        .zip(&mut arena.node_state)
        .enumerate()
    {
        state.position_identity = (slot + 1) as u64;
        assert_eq!(state.top_left, Some(initial_position(record.id)));
    }
    for (slot, edge) in arena.ordered_graph.edges.iter().enumerate() {
        let mut points = vec![
            arena.node_state[edge.from].top_left.unwrap(),
            arena.node_state[edge.to].top_left.unwrap(),
            Point { x: 99.0, y: 99.0 },
            Point { x: 100.0, y: 100.0 },
        ];
        points.truncate(2);
        arena.edge_routes.insert(slot, points);
    }
    let before = topology(&arena);
    let positions: Vec<_> = arena
        .node_state
        .iter()
        .map(|node| (node.top_left, node.position_identity))
        .collect();
    let routes = arena.edge_routes.clone();
    let backings: Vec<_> = (0..routes.len())
        .map(|edge| {
            (
                arena.edge_routes[&edge].as_ptr(),
                arena.edge_routes[&edge].capacity(),
            )
        })
        .collect();

    let polls = cancel_after(
        |arena| {
            arena
                .ordered_graph
                .nodes
                .iter()
                .zip(&arena.node_state)
                .any(|(record, state)| {
                    state
                        .top_left
                        .is_some_and(|point| point != initial_position(record.id))
                })
        },
        |cancellation| {
            stage::place(
                &mut arena,
                view,
                &mut GoRand::new(1),
                cancellation,
                None,
                place,
            )
        },
    );

    assert_eq!(topology(&arena), before);
    assert_eq!(
        arena
            .node_state
            .iter()
            .map(|node| (node.top_left, node.position_identity))
            .collect::<Vec<_>>(),
        positions
    );
    assert_eq!(arena.edge_routes, routes);
    for (edge, (backing, capacity)) in backings.into_iter().enumerate() {
        assert_eq!(arena.edge_routes[&edge].as_ptr(), backing);
        assert_eq!(arena.edge_routes[&edge].capacity(), capacity);
    }
    assert_eq!(polls, 40);
}
