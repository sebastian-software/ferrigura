// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/placement/node_placement.go.

use std::{cell::Cell, collections::HashMap};

use serde::Serialize;

use super::child_order::{ChildAbduction, ChildOrderError, place_children_order};
use crate::layout_graph::{
    LayoutGraph,
    source_views::{GraphArena, ViewId},
};
use crate::limits::{CancelReason, Cancellation};
use crate::{Error, Graph};

pub(crate) type ChildAbductions = HashMap<Option<usize>, Vec<Option<ChildAbduction>>>;

pub(crate) enum Boundary<'a> {
    SingleNode,
    ChildView(ViewId),
    ChildOrder(ViewId, &'a [usize]),
    BeforeAssignNears(ViewId),
}

/// Visits the original graph's container scopes as placeNodes does. The caller
/// supplies current abduction endpoints for child ordering. Fixed obstacles,
/// edge rebinding, loop offsets and local placement are the adjoining phases.
pub(crate) fn visit_child_views(
    arena: &mut GraphArena,
    source: ViewId,
    abductions: &ChildAbductions,
    cancellation: Cancellation<'_>,
    mut observe: impl FnMut(&GraphArena, Option<usize>, Boundary<'_>),
) -> Result<(), ChildOrderError> {
    visit(arena, source, None, abductions, cancellation, &mut observe)
}

fn visit(
    arena: &mut GraphArena,
    source: ViewId,
    root: Option<usize>,
    abductions: &ChildAbductions,
    cancellation: Cancellation<'_>,
    observe: &mut impl FnMut(&GraphArena, Option<usize>, Boundary<'_>),
) -> Result<(), ChildOrderError> {
    match arena.view(source).nodes.len() {
        0 => return Ok(()),
        1 => {
            observe(arena, root, Boundary::SingleNode);
            return Ok(());
        }
        _ => {}
    }

    let children_graph = arena.new_view();
    arena.copy_entities_from(children_graph, source);
    let children = arena
        .containers(source)
        .get(&root)
        .cloned()
        .unwrap_or_default();
    for &child in &children {
        arena.view_mut(children_graph).nodes.push(child);
        arena.node_state[child].graph = Some(children_graph);
    }
    if children.is_empty() {
        observe(arena, root, Boundary::ChildView(children_graph));
        return Ok(());
    }

    let restore_owners = RestoreSourceOwners { arena, source };
    let arena = &mut *restore_owners.arena;
    observe(arena, root, Boundary::ChildView(children_graph));
    let children: Vec<_> = children.into_iter().map(Some).collect();
    let order = place_children_order(
        &children,
        abductions.get(&root).map_or(&[], Vec::as_slice),
        cancellation,
    )?;
    observe(arena, root, Boundary::ChildOrder(children_graph, &order));

    for child in order {
        if arena.node_state[child].has_hierarchy {
            continue;
        }
        if arena.node_state[child].is_container {
            visit(
                arena,
                source,
                Some(child),
                abductions,
                cancellation,
                observe,
            )?;
            arena.copy_containers_from(children_graph, source);
        }
        if arena.node_state[child].is_cluster_vessel {
            let cluster = arena.clusters(source)[&child];
            let members = arena.cluster_records[cluster.0].nodes.clone();
            for member in members {
                if arena.node_state[member].is_container {
                    visit(
                        arena,
                        source,
                        Some(member),
                        abductions,
                        cancellation,
                        observe,
                    )?;
                    arena.copy_containers_from(children_graph, source);
                }
            }
        }
    }
    observe(arena, root, Boundary::BeforeAssignNears(children_graph));
    Ok(())
}

struct RestoreSourceOwners<'a> {
    arena: &'a mut GraphArena,
    source: ViewId,
}

impl Drop for RestoreSourceOwners<'_> {
    fn drop(&mut self) {
        self.arena.reset_active_node_owners(self.source);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HierarchyCheckpoint {
    phase: &'static str,
    root: Option<i64>,
    view: Option<usize>,
    nodes: Vec<i64>,
    order: Vec<i64>,
    owners: Vec<(i64, Option<usize>)>,
}

#[derive(Serialize)]
struct HierarchyTrace {
    checkpoints: Vec<HierarchyCheckpoint>,
    error: Option<String>,
}

/// Observes ordered source child views and node owners up to the proximity phase
/// for a freshly measured hierarchy with no edges. The optional authored scope
/// ID cancels immediately after its child view acquires ownership.
///
/// # Errors
/// Returns invalid measurements, an unknown cancellation scope, or a graph
/// that requires edge abduction.
pub fn placement_child_views_checkpoints(
    input: &Graph,
    cancel_on_scope: Option<&str>,
) -> Result<impl Serialize, Error> {
    let translated = LayoutGraph::translate(input)?;
    if !translated.edges.is_empty() {
        return Err(Error::UnsupportedGraph);
    }
    let cancel_scope = cancel_on_scope
        .map(|id| {
            translated
                .nodes
                .iter()
                .position(|node| {
                    input.nodes[node.input_index].id == id && !node.children.is_empty()
                })
                .ok_or(Error::InvalidGraph)
        })
        .transpose()?;
    let mut arena = GraphArena::from_layout_graph(translated);
    let root = arena.root();
    let mut checkpoints = Vec::new();
    let mut views = HashMap::from([(root, 0)]);
    let cancelled = Cell::new(false);
    let poll = || cancelled.get().then_some(CancelReason::Cancelled);
    let mut record = |arena: &GraphArena, scope: Option<usize>, phase, view, order: &[usize]| {
        if let Some(view) = view {
            let next = views.len();
            views.entry(view).or_insert(next);
        }
        let id = |node: usize| arena.ordered_graph.nodes[node].id;
        checkpoints.push(HierarchyCheckpoint {
            phase,
            root: scope.map(id),
            view: view.map(|view| views[&view]),
            nodes: view.map_or_else(Vec::new, |view| {
                arena.view(view).nodes.iter().copied().map(id).collect()
            }),
            order: order.iter().copied().map(id).collect(),
            owners: arena
                .view(root)
                .nodes
                .iter()
                .map(|&node| {
                    (
                        id(node),
                        arena.node_state[node].graph.map(|view| views[&view]),
                    )
                })
                .collect(),
        });
    };
    let result = visit_child_views(
        &mut arena,
        root,
        &ChildAbductions::new(),
        Cancellation::Poll(&poll),
        |arena, scope, boundary| {
            let (phase, view, order) = match boundary {
                Boundary::SingleNode => ("singleNode", None, &[][..]),
                Boundary::ChildView(view) => {
                    if cancel_scope.is_some() && scope == cancel_scope {
                        cancelled.set(true);
                    }
                    ("children", Some(view), &[][..])
                }
                Boundary::ChildOrder(view, order) => ("order", Some(view), order),
                Boundary::BeforeAssignNears(view) => ("beforeAssignNears", Some(view), &[][..]),
            };
            record(arena, scope, phase, view, order);
        },
    );
    record(&arena, None, "returned", None, &[]);
    let error = match result {
        Ok(()) => None,
        Err(ChildOrderError::Cancelled(error)) => Some(error.to_string()),
        Err(error) => return Err(error.into_layout_error()),
    };
    Ok(HierarchyTrace { checkpoints, error })
}
