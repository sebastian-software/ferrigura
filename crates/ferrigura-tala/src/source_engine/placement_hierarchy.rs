// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/placement/node_placement.go.

use std::{cell::Cell, collections::HashMap};

use serde::Serialize;

use super::child_order::{ChildAbduction, ChildOrderError, place_children_order};
use crate::layout_graph::{
    HerdSide, LayoutGraph,
    source_views::{AssignHerdsError, AssignNearsError, GraphArena, SourceEdgeAbduction, ViewId},
};
use crate::limits::{CancelReason, Cancellation};
use crate::{Error, Graph};

pub(crate) enum Boundary<'a> {
    SingleNode,
    ChildView(ViewId),
    EdgesAbducted(ViewId, &'a [SourceEdgeAbduction]),
    ChildOrder(ViewId, &'a [usize]),
    BeforeAssignNears(ViewId),
    AfterAssignNears(ViewId),
    AfterAssignHerds(ViewId),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum VisitError {
    ChildOrder(ChildOrderError),
    AssignNears(AssignNearsError),
    AssignHerds(AssignHerdsError),
}

impl VisitError {
    pub(super) fn into_layout_error(self) -> Error {
        match self {
            Self::ChildOrder(error) => error.into_layout_error(),
            Self::AssignNears(error) => error.into_layout_error(),
            Self::AssignHerds(error) => error.into_layout_error(),
        }
    }
}

/// Visits the original graph's container scopes as placeNodes does, including
/// container-edge rebinding and inherited group endpoints. Fixed obstacles,
/// loop offsets and local placement are adjoining phases.
pub(crate) fn visit_child_views(
    arena: &mut GraphArena,
    source: ViewId,
    cancellation: Cancellation<'_>,
    mut observe: impl FnMut(&GraphArena, Option<usize>, Boundary<'_>),
) -> Result<(), VisitError> {
    arena.with_common_uncle_siblings(source, |arena| {
        visit(arena, source, None, &[], cancellation, &mut observe)
    })
}

fn visit(
    arena: &mut GraphArena,
    source: ViewId,
    root: Option<usize>,
    parent_abductions: &[SourceEdgeAbduction],
    cancellation: Cancellation<'_>,
    observe: &mut impl FnMut(&GraphArena, Option<usize>, Boundary<'_>),
) -> Result<(), VisitError> {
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

    let mut transaction = ChildViewTransaction {
        arena,
        source,
        abductions: Vec::new(),
    };
    let arena = &mut *transaction.arena;
    observe(arena, root, Boundary::ChildView(children_graph));
    transaction.abductions = arena.abduct_container_edges(source, root, children_graph);
    observe(
        arena,
        root,
        Boundary::EdgesAbducted(children_graph, &transaction.abductions),
    );
    let children: Vec<_> = children.into_iter().map(Some).collect();
    let order_abductions: Vec<_> = transaction
        .abductions
        .iter()
        .map(|abduction| {
            Some(ChildAbduction {
                current_from: abduction.current_from,
                current_to: abduction.current_to,
            })
        })
        .collect();
    let order = place_children_order(&children, &order_abductions, cancellation)
        .map_err(VisitError::ChildOrder)?;
    observe(arena, root, Boundary::ChildOrder(children_graph, &order));

    for child in order {
        if arena.node_state[child].hierarchy.is_some() {
            continue;
        }
        if arena.node_state[child].is_container {
            visit(
                arena,
                source,
                Some(child),
                &transaction.abductions,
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
                        &transaction.abductions,
                        cancellation,
                        observe,
                    )?;
                    arena.copy_containers_from(children_graph, source);
                }
            }
        }
    }
    observe(arena, root, Boundary::BeforeAssignNears(children_graph));
    arena
        .assign_nears(children_graph, root, parent_abductions, cancellation)
        .map_err(VisitError::AssignNears)?;
    observe(arena, root, Boundary::AfterAssignNears(children_graph));
    arena
        .assign_herds(children_graph, root, parent_abductions, cancellation)
        .map_err(VisitError::AssignHerds)?;
    observe(arena, root, Boundary::AfterAssignHerds(children_graph));
    Ok(())
}

struct ChildViewTransaction<'a> {
    arena: &'a mut GraphArena,
    source: ViewId,
    abductions: Vec<SourceEdgeAbduction>,
}

impl Drop for ChildViewTransaction<'_> {
    fn drop(&mut self) {
        self.arena
            .restore_edge_abductions(self.source, &mut self.abductions);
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
    view_edges: Vec<usize>,
    endpoints: Vec<[i64; 2]>,
    incidence: Vec<Vec<usize>>,
    abductions: Vec<AbductionCheckpoint>,
    near_rows: Vec<Vec<i64>>,
    herd_rows: Vec<(i64, HerdSide, usize, usize)>,
}

#[derive(Serialize)]
struct AbductionCheckpoint {
    edge: usize,
    original: [Option<i64>; 2],
    current: [Option<i64>; 2],
}

#[derive(Serialize)]
struct HierarchyTrace {
    checkpoints: Vec<HierarchyCheckpoint>,
    error: Option<String>,
}

/// Observes ordered source child views and node owners up to the proximity phase
/// for a freshly measured hierarchy. The optional authored scope ID cancels
/// after its child view acquires ownership, at child ordering's first poll.
///
/// # Errors
/// Returns invalid measurements or an unknown cancellation scope.
pub fn placement_child_views_checkpoints(
    input: &Graph,
    cancel_on_scope: Option<&str>,
) -> Result<impl Serialize, Error> {
    let translated = LayoutGraph::translate(input)?;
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
    let mut record = |arena: &GraphArena,
                      scope: Option<usize>,
                      phase,
                      view,
                      order: &[usize],
                      abductions: &[SourceEdgeAbduction]| {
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
            view_edges: view.map_or_else(Vec::new, |view| arena.view(view).edges.clone()),
            endpoints: arena
                .view(root)
                .edges
                .iter()
                .map(|&slot| {
                    let edge = &arena.ordered_graph.edges[slot];
                    [id(edge.from), id(edge.to)]
                })
                .collect(),
            incidence: arena
                .view(root)
                .nodes
                .iter()
                .map(|&node| arena.ordered_graph.nodes[node].incident_edges.clone())
                .collect(),
            near_rows: view
                .filter(|_| phase == "afterAssignNears")
                .map_or_else(Vec::new, |view| {
                    arena
                        .view(view)
                        .nodes
                        .iter()
                        .filter_map(|&node| {
                            let neighbors = &arena.node_state[node].nears;
                            if neighbors.is_empty() {
                                return None;
                            }
                            let mut row = vec![id(node)];
                            row.extend(neighbors.iter().copied().map(id));
                            row[1..].sort_unstable();
                            Some(row)
                        })
                        .collect()
                }),
            herd_rows: view
                .filter(|_| phase == "afterAssignHerds")
                .map_or_else(Vec::new, |view| {
                    arena
                        .view(view)
                        .nodes
                        .iter()
                        .filter_map(|&node| {
                            let row = arena.herd_assignment(node)?;
                            Some((
                                id(node),
                                row.orientation.side()?,
                                row.same_side_paired.len(),
                                row.opposite_side_paired.len(),
                            ))
                        })
                        .collect()
                }),
            abductions: abductions
                .iter()
                .map(|a| AbductionCheckpoint {
                    edge: a.edge,
                    original: [a.original_from.map(id), a.original_to.map(id)],
                    current: [a.current_from.map(id), a.current_to.map(id)],
                })
                .collect(),
        });
    };
    let result = visit_child_views(
        &mut arena,
        root,
        Cancellation::Poll(&poll),
        |arena, scope, boundary| {
            let (phase, view, order, abductions) = match boundary {
                Boundary::SingleNode => ("singleNode", None, &[][..], &[][..]),
                Boundary::ChildView(view) => {
                    if cancel_scope.is_some() && scope == cancel_scope {
                        cancelled.set(true);
                    }
                    ("children", Some(view), &[][..], &[][..])
                }
                Boundary::EdgesAbducted(view, abductions) => {
                    ("abducted", Some(view), &[][..], abductions)
                }
                Boundary::ChildOrder(view, order) => ("order", Some(view), order, &[][..]),
                Boundary::BeforeAssignNears(view) => {
                    ("beforeAssignNears", Some(view), &[][..], &[][..])
                }
                Boundary::AfterAssignNears(view) => {
                    ("afterAssignNears", Some(view), &[][..], &[][..])
                }
                Boundary::AfterAssignHerds(view) => {
                    ("afterAssignHerds", Some(view), &[][..], &[][..])
                }
            };
            record(arena, scope, phase, view, order, abductions);
        },
    );
    record(&arena, None, "returned", None, &[], &[]);
    let error = match result {
        Ok(()) => None,
        Err(
            VisitError::ChildOrder(ChildOrderError::Cancelled(error))
            | VisitError::AssignNears(AssignNearsError::Work(error)),
        ) => Some(error.to_string()),
        Err(VisitError::ChildOrder(error)) => return Err(error.into_layout_error()),
        Err(VisitError::AssignNears(error)) => return Err(error.into_layout_error()),
        Err(VisitError::AssignHerds(error)) => return Err(error.into_layout_error()),
    };
    Ok(HierarchyTrace { checkpoints, error })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::{WorkError, WorkErrorKind};

    #[test]
    fn cancellation_restores_edge_abductions_and_source_graph_owners() {
        let input: Graph = serde_json::from_value(serde_json::json!({
            "nodes": [
                { "id": "container", "isGroup": true, "shape": "rect", "width": 100,
                  "height": 100, "label": "", "labelWidth": 0, "labelHeight": 0 },
                { "id": "nested", "parentId": "container", "isGroup": false, "shape": "rect",
                  "width": 10, "height": 10, "label": "", "labelWidth": 0, "labelHeight": 0 },
                { "id": "sibling", "isGroup": false, "shape": "rect", "width": 10,
                  "height": 10, "label": "", "labelWidth": 0, "labelHeight": 0 },
            ],
            "edges": [{
                "id": "edge", "source": "nested", "target": "sibling",
                "sourceArrow": false, "targetArrow": true,
                "label": "", "labelWidth": 0, "labelHeight": 0,
            }],
        }))
        .unwrap();
        let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input).unwrap());
        let root = arena.root();
        let incidence: Vec<_> = arena
            .ordered_graph
            .nodes
            .iter()
            .map(|node| node.incident_edges.clone())
            .collect();

        let error = visit_child_views(
            &mut arena,
            root,
            Cancellation::Poll(&|| Some(CancelReason::Cancelled)),
            |_, _, _| {},
        )
        .unwrap_err();
        assert_eq!(
            error,
            VisitError::ChildOrder(ChildOrderError::Cancelled(WorkError {
                location: "PlaceChildrenOrder",
                kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
            }))
        );
        assert_eq!(arena.view(root).edges, [0]);
        let edge = &arena.ordered_graph.edges[0];
        assert_eq!((edge.from, edge.to), (1, 2));
        for (&node, expected) in arena.view(root).nodes.iter().zip(incidence) {
            assert_eq!(arena.node_state[node].graph, Some(root));
            assert_eq!(arena.ordered_graph.nodes[node].incident_edges, expected);
        }
    }
}
