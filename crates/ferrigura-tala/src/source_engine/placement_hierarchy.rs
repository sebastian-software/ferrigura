// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/placement/node_placement.go.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

use serde::Serialize;

use super::child_order::{ChildAbduction, ChildOrderError, place_children_order};
use crate::geometry::Box;
use crate::layout_graph::{
    HerdSide, LayoutGraph,
    source_views::{
        DetachNearsError, GraphArena, NodeGraphOwnershipJournal, NodeGraphOwnershipSnapshot,
        PlacementNearJournal, SnapshotError, SourceEdgeAbduction, SplitError, SplitOptions, ViewId,
        herds::AssignHerdsError, nears::AssignNearsError,
    },
};
use crate::limits::{CancelReason, Cancellation};
use crate::{Error, Graph, Point};

pub(crate) enum Boundary<'a> {
    SingleNode,
    ChildView(ViewId),
    EdgesAbducted(ViewId, &'a [SourceEdgeAbduction]),
    ChildOrder(ViewId, &'a [usize]),
    BeforeAssignNears(ViewId),
    AfterAssignNears(ViewId),
    AfterAssignHerds(ViewId),
    NearsDetached(ViewId),
    Split(ViewId, &'a [ViewId]),
}

/// The graph view for one recursive call and its immediate children.
#[derive(Clone, Copy)]
pub(crate) struct PlacementScope<'a> {
    pub(crate) source: ViewId,
    pub(crate) root: Option<usize>,
    pub(crate) children: ViewId,
    pub(crate) ancestor_obstacles: &'a [Box],
}

pub(crate) enum PlacementStep<'a> {
    Begin,
    Single {
        node: usize,
    },
    Local {
        view: ViewId,
        abductions: &'a [SourceEdgeAbduction],
        place_orthogonally: bool,
    },
    Direct {
        view: ViewId,
        abductions: &'a [SourceEdgeAbduction],
    },
    Pack {
        components: &'a [ViewId],
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum VisitError {
    ChildOrder(ChildOrderError),
    AssignNears(AssignNearsError),
    AssignHerds(AssignHerdsError),
    DetachNears(DetachNearsError),
    Ownership(SnapshotError),
    Split(SplitError),
    Continuation(Error),
}

impl VisitError {
    pub(super) fn into_layout_error(self) -> Error {
        match self {
            Self::ChildOrder(error) => error.into_layout_error(),
            Self::AssignNears(error) => error.into_layout_error(),
            Self::AssignHerds(error) => error.into_layout_error(),
            Self::DetachNears(error) => error.into_layout_error(),
            Self::Ownership(error) => error.into_layout_error(),
            Self::Split(error) => error.into_layout_error(),
            Self::Continuation(error) => error,
        }
    }
}

/// Visits the original graph's container scopes as placeNodes does, including
/// container-edge rebinding, inherited group endpoints, and each local view.
/// The continuation receives each locally owned component, then its restored
/// authored endpoints for orientation. Packing receives every component
/// after cross-scope near hints have been restored.
pub(crate) fn visit_child_views(
    arena: &mut GraphArena,
    source: ViewId,
    cancellation: Cancellation<'_>,
    mut observe: impl FnMut(&GraphArena, Option<usize>, Boundary<'_>),
    mut continue_placement: impl FnMut(
        &mut GraphArena,
        PlacementScope<'_>,
        PlacementStep<'_>,
    ) -> Result<(), Error>,
) -> Result<(), VisitError> {
    arena.with_common_uncle_siblings(source, |arena| {
        let snapshot = arena
            .snapshot_node_graph_ownership(source, cancellation)
            .map_err(VisitError::Ownership)?;
        let mut transaction = RootOwnership {
            arena,
            snapshot: Some(snapshot),
        };
        continue_placement(
            transaction.arena,
            PlacementScope {
                source,
                root: None,
                children: source,
                ancestor_obstacles: &[],
            },
            PlacementStep::Begin,
        )
        .map_err(VisitError::Continuation)?;
        visit(
            transaction.arena,
            source,
            ScopeInput {
                root: None,
                parent_abductions: &[],
                ancestor_obstacles: &mut [],
            },
            cancellation,
            &mut observe,
            &mut continue_placement,
        )?;
        transaction.arena.set_node_owners(source, source);
        transaction.arena.compute_cell_size(source);
        transaction.arena.view_mut(source).routing_costs_mut().turn = 0.0;
        transaction.snapshot = None;
        Ok(())
    })
}

struct RootOwnership<'a> {
    arena: &'a mut GraphArena,
    snapshot: Option<NodeGraphOwnershipSnapshot>,
}

impl Drop for RootOwnership<'_> {
    fn drop(&mut self) {
        if let Some(snapshot) = self.snapshot.take() {
            snapshot.restore(self.arena);
        }
    }
}

struct ScopeInput<'a> {
    root: Option<usize>,
    parent_abductions: &'a [SourceEdgeAbduction],
    ancestor_obstacles: &'a mut [Box],
}

fn visit(
    arena: &mut GraphArena,
    source: ViewId,
    input: ScopeInput<'_>,
    cancellation: Cancellation<'_>,
    observe: &mut impl FnMut(&GraphArena, Option<usize>, Boundary<'_>),
    continue_placement: &mut impl FnMut(
        &mut GraphArena,
        PlacementScope<'_>,
        PlacementStep<'_>,
    ) -> Result<(), Error>,
) -> Result<(), VisitError> {
    let ScopeInput {
        root,
        parent_abductions,
        ancestor_obstacles,
    } = input;
    match arena.view(source).nodes.len() {
        0 => return Ok(()),
        1 => {
            observe(arena, root, Boundary::SingleNode);
            let node = arena.view(source).nodes[0];
            return continue_placement(
                arena,
                PlacementScope {
                    source,
                    root,
                    children: source,
                    ancestor_obstacles,
                },
                PlacementStep::Single { node },
            )
            .map_err(VisitError::Continuation);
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

    let mut fixed_obstacles: Vec<_> = children
        .iter()
        .filter_map(|&slot| {
            let node = &arena.ordered_graph.nodes[slot];
            let point = node.fixed_top_left?;
            Some(Box {
                x: point.x,
                y: point.y,
                width: node.width,
                height: node.height,
            })
        })
        .collect();
    let fixed_root = root.and_then(|slot| arena.ordered_graph.nodes[slot].fixed_top_left);
    let ancestors = AncestorObstacles::new(ancestor_obstacles, fixed_root);

    let mut transaction = ChildViewTransaction {
        arena,
        source,
        abductions: Vec::new(),
        detached_nears: None,
        split: None,
        restored: false,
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
                ScopeInput {
                    root: Some(child),
                    parent_abductions: &transaction.abductions,
                    ancestor_obstacles: &mut fixed_obstacles,
                },
                cancellation,
                observe,
                continue_placement,
            )?;
            arena
                .refresh_source_loop_offsets(child)
                .map_err(VisitError::Continuation)?;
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
                        ScopeInput {
                            root: Some(member),
                            parent_abductions: &transaction.abductions,
                            ancestor_obstacles: &mut fixed_obstacles,
                        },
                        cancellation,
                        observe,
                        continue_placement,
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
    transaction.detached_nears = Some(
        arena
            .detach_placement_nears(children_graph, cancellation)
            .map_err(VisitError::DetachNears)?,
    );
    observe(arena, root, Boundary::NearsDetached(children_graph));

    let (components, ownership) = arena
        .split_subgraphs_with_new_guard(
            children_graph,
            SplitOptions {
                include_containers: false,
                include_nears: true,
                traverse_trees: true,
            },
            cancellation,
        )
        .map_err(VisitError::Split)?;
    transaction.split = Some(ownership);
    observe(arena, root, Boundary::Split(children_graph, &components));

    let scope = PlacementScope {
        source,
        root,
        children: children_graph,
        ancestor_obstacles: ancestors.bounds,
    };
    for &view in &components {
        arena.compute_cell_size(view);
        arena.set_node_owners(view, view);
        let node = arena.view(view).nodes[0];
        let place_orthogonally = arena.node_state[node].hierarchy.is_none();
        continue_placement(
            arena,
            scope,
            PlacementStep::Local {
                view,
                abductions: &transaction.abductions,
                place_orthogonally,
            },
        )
        .map_err(VisitError::Continuation)?;

        arena.restore_edge_abductions(view, &mut transaction.abductions);
        let directed = continue_placement(
            arena,
            scope,
            PlacementStep::Direct {
                view,
                abductions: &transaction.abductions,
            },
        );
        arena.apply_edge_abductions(&transaction.abductions);
        directed.map_err(VisitError::Continuation)?;
    }

    transaction.restore_nears();
    continue_placement(
        transaction.arena,
        scope,
        PlacementStep::Pack {
            components: &components,
        },
    )
    .map_err(VisitError::Continuation)?;
    transaction.restore_graph();
    transaction.split = None;
    Ok(())
}

struct AncestorObstacles<'a> {
    bounds: &'a mut [Box],
    translation: Option<Point>,
}

impl<'a> AncestorObstacles<'a> {
    fn new(bounds: &'a mut [Box], fixed_root: Option<Point>) -> Self {
        const CONTAINER_PADDING: f64 = 60.0;
        let translation = if bounds.len() > 1 {
            fixed_root
                .map(|root| Point {
                    x: -root.x - CONTAINER_PADDING,
                    y: -root.y - CONTAINER_PADDING,
                })
                .filter(|delta| *delta != Point { x: 0.0, y: 0.0 })
        } else {
            None
        };
        if let Some(delta) = translation {
            for obstacle in &mut *bounds {
                obstacle.x += delta.x;
                obstacle.y += delta.y;
            }
        }
        Self {
            bounds,
            translation,
        }
    }
}

impl Drop for AncestorObstacles<'_> {
    fn drop(&mut self) {
        if let Some(delta) = self.translation {
            for obstacle in &mut *self.bounds {
                obstacle.x -= delta.x;
                obstacle.y -= delta.y;
            }
        }
    }
}

struct ChildViewTransaction<'a> {
    arena: &'a mut GraphArena,
    source: ViewId,
    abductions: Vec<SourceEdgeAbduction>,
    detached_nears: Option<PlacementNearJournal>,
    split: Option<NodeGraphOwnershipJournal>,
    restored: bool,
}

impl ChildViewTransaction<'_> {
    fn restore_nears(&mut self) {
        if let Some(mut near) = self.detached_nears.take() {
            near.restore(self.arena);
        }
    }

    fn restore_graph(&mut self) {
        self.arena
            .restore_edge_abductions(self.source, &mut self.abductions);
        self.arena.set_node_owners(self.source, self.source);
        self.restored = true;
    }
}

impl Drop for ChildViewTransaction<'_> {
    fn drop(&mut self) {
        if let Some(split) = self.split.take() {
            split.restore(self.arena);
        }
        self.restore_nears();
        if !self.restored {
            self.restore_graph();
        }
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
    components: Vec<usize>,
    cell_size: Option<f64>,
    place_orthogonally: Option<bool>,
    ancestor_obstacles: Vec<Box>,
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

/// Observes ordered source views and node owners through the packing handoff
/// for a freshly measured hierarchy. The optional authored scope ID cancels
/// after its child view acquires ownership, at child ordering's first poll.
///
/// # Errors
/// Returns invalid measurements or an unknown cancellation scope.
pub fn placement_child_views_checkpoints(
    input: &Graph,
    cancel_on_scope: Option<&str>,
) -> Result<impl Serialize, Error> {
    placement_child_views_with_fixed_checkpoints(input, cancel_on_scope, &HashMap::new())
}

/// Observes authored fixed positions in the same recursive source views.
/// # Errors
/// Returns invalid measurements or an unknown cancellation scope.
pub fn placement_child_views_with_fixed_checkpoints(
    input: &Graph,
    cancel_on_scope: Option<&str>,
    fixed: &HashMap<String, Point>,
) -> Result<impl Serialize + use<>, Error> {
    let mut translated = LayoutGraph::translate(input)?;
    for node in &mut translated.nodes {
        node.fixed_top_left = fixed.get(&input.nodes[node.input_index].id).copied();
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
    let record = |arena: &GraphArena,
                  source: ViewId,
                  scope: Option<usize>,
                  phase,
                  view: Option<ViewId>,
                  order: &[usize],
                  abductions: &[SourceEdgeAbduction],
                  components: &[ViewId],
                  place_orthogonally,
                  ancestors: &[Box]| {
        for view in view.into_iter().chain(components.iter().copied()) {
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
                .view(source)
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
                .view(source)
                .edges
                .iter()
                .map(|&slot| {
                    let edge = &arena.ordered_graph.edges[slot];
                    [id(edge.from), id(edge.to)]
                })
                .collect(),
            incidence: arena
                .view(source)
                .nodes
                .iter()
                .map(|&node| arena.ordered_graph.nodes[node].incident_edges.clone())
                .collect(),
            near_rows: view
                .filter(|_| matches!(phase, "afterAssignNears" | "nearsDetached" | "beforePack"))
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
            components: components.iter().map(|view| views[view]).collect(),
            // Container sizes at this boundary depend on the earlier local
            // and packing callbacks. This replay observes the leaf-only cells.
            cell_size: view
                .filter(|&view| {
                    phase == "beforeLocal"
                        && arena
                            .view(view)
                            .nodes
                            .iter()
                            .all(|&node| !arena.node_state[node].is_container)
                })
                .map(|view| arena.view(view).cell_size),
            place_orthogonally,
            ancestor_obstacles: ancestors.to_vec(),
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
    let record = RefCell::new(record);
    let result = visit_child_views(
        &mut arena,
        root,
        Cancellation::Poll(&poll),
        |arena, scope, boundary| {
            let (phase, view, order, abductions, components) = match boundary {
                Boundary::SingleNode => ("singleNode", None, &[][..], &[][..], &[][..]),
                Boundary::ChildView(view) => {
                    if cancel_scope.is_some() && scope == cancel_scope {
                        cancelled.set(true);
                    }
                    ("children", Some(view), &[][..], &[][..], &[][..])
                }
                Boundary::EdgesAbducted(view, abductions) => {
                    ("abducted", Some(view), &[][..], abductions, &[][..])
                }
                Boundary::ChildOrder(view, order) => ("order", Some(view), order, &[][..], &[][..]),
                Boundary::BeforeAssignNears(view) => {
                    ("beforeAssignNears", Some(view), &[][..], &[][..], &[][..])
                }
                Boundary::AfterAssignNears(view) => {
                    ("afterAssignNears", Some(view), &[][..], &[][..], &[][..])
                }
                Boundary::AfterAssignHerds(view) => {
                    ("afterAssignHerds", Some(view), &[][..], &[][..], &[][..])
                }
                Boundary::NearsDetached(view) => {
                    ("nearsDetached", Some(view), &[][..], &[][..], &[][..])
                }
                Boundary::Split(view, components) => {
                    ("split", Some(view), &[][..], &[][..], components)
                }
            };
            record.borrow_mut()(
                arena,
                root,
                scope,
                phase,
                view,
                order,
                abductions,
                components,
                None,
                &[],
            );
        },
        |arena, scope, phase| {
            match phase {
                PlacementStep::Begin | PlacementStep::Single { .. } => {}
                PlacementStep::Local {
                    view,
                    abductions,
                    place_orthogonally,
                } => record.borrow_mut()(
                    arena,
                    scope.source,
                    scope.root,
                    "beforeLocal",
                    Some(view),
                    &[],
                    abductions,
                    &[],
                    Some(place_orthogonally),
                    scope.ancestor_obstacles,
                ),
                PlacementStep::Direct { view, abductions } => record.borrow_mut()(
                    arena,
                    scope.source,
                    scope.root,
                    "beforeDirect",
                    Some(view),
                    &[],
                    abductions,
                    &[],
                    None,
                    &[],
                ),
                PlacementStep::Pack { components } => record.borrow_mut()(
                    arena,
                    scope.source,
                    scope.root,
                    "beforePack",
                    Some(scope.children),
                    &[],
                    &[],
                    components,
                    None,
                    scope.ancestor_obstacles,
                ),
            }
            Ok(())
        },
    );
    record.into_inner()(
        &arena,
        root,
        None,
        "returned",
        None,
        &[],
        &[],
        &[],
        None,
        &[],
    );
    let error = match result {
        Ok(()) => None,
        Err(
            VisitError::ChildOrder(ChildOrderError::Cancelled(error))
            | VisitError::AssignNears(AssignNearsError::Work(error))
            | VisitError::AssignHerds(AssignHerdsError::Cancelled(error))
            | VisitError::DetachNears(DetachNearsError::Work(error))
            | VisitError::Ownership(SnapshotError::Work(error))
            | VisitError::Split(SplitError::Work(error)),
        ) => Some(error.to_string()),
        Err(error) => return Err(error.into_layout_error()),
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

        let rebound = Cell::new(false);
        let error = visit_child_views(
            &mut arena,
            root,
            Cancellation::Poll(&|| rebound.get().then_some(CancelReason::Cancelled)),
            |_, _, boundary| {
                if let Boundary::EdgesAbducted(..) = boundary {
                    rebound.set(true);
                }
            },
            |_, _, _| Ok(()),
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

    /// The extra node is only reachable through the same-scope near hint.
    /// A failed split continuation must restore its earlier, non-root owner.
    fn fixture_for_local_lifetime() -> (GraphArena, ViewId) {
        use crate::layout_graph::source_views::{HierarchyId, HierarchyView};

        let input = Graph {
            direction: None,
            nodes: (0..4)
                .map(|index| crate::Node {
                    id: format!("node{index}"),
                    parent_id: None,
                    direction: None,
                    is_group: false,
                    shape: "rect".to_owned(),
                    width: 10.0,
                    height: 10.0,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
            edges: Vec::new(),
        };
        let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input).unwrap());
        let root = arena.root();
        let prior = arena.new_view();
        arena.view_mut(root).nodes.truncate(3);
        arena.containers_mut(root).insert(None, vec![0, 1, 2]);
        arena.view_mut(prior).nodes.push(3);
        arena.node_state[3].graph = Some(prior);
        arena.hierarchy_records.push(HierarchyView {
            levels: [(0, 0), (1, 1)].into_iter().collect(),
            level_count: 2,
        });
        arena.node_state[0].hierarchy = Some(HierarchyId(0));
        arena.node_state[1].hierarchy = Some(HierarchyId(0));
        for (left, right) in [(0, 1), (1, 2), (2, 3)] {
            arena.node_state[left].nears.insert(right);
            arena.node_state[right].nears.insert(left);
        }
        (arena, prior)
    }

    #[test]
    fn local_and_packing_callbacks_observe_real_component_ownership() {
        let (mut arena, prior) = fixture_for_local_lifetime();
        let root = arena.root();
        let mut phases = Vec::new();
        visit_child_views(
            &mut arena,
            root,
            Cancellation::None,
            |_, _, _| {},
            |arena, scope, phase| {
                assert_eq!(scope.source, root);
                assert_eq!(scope.root, None);
                assert_eq!(arena.view(scope.children).nodes, [0, 1, 2]);
                match phase {
                    PlacementStep::Begin | PlacementStep::Single { .. } => {}
                    PlacementStep::Local {
                        view,
                        abductions,
                        place_orthogonally,
                    } => {
                        assert!(abductions.is_empty());
                        assert_eq!(arena.view(view).cell_size, 10.0);
                        assert_eq!(
                            arena.node_state[arena.view(view).nodes[0]].graph,
                            Some(view)
                        );
                        assert!(!arena.node_state[1].nears.contains(&2));
                        assert!(!arena.node_state[2].nears.contains(&1));
                        assert_eq!(place_orthogonally, arena.view(view).nodes == [2, 3]);
                        phases.push(view);
                    }
                    PlacementStep::Direct { view, abductions } => {
                        assert_eq!(phases.last(), Some(&view));
                        assert!(abductions.is_empty());
                    }
                    PlacementStep::Pack { components } => {
                        assert_eq!(components, phases);
                        assert_eq!(components.len(), 2);
                        assert_eq!(arena.view(components[0]).nodes, [0, 1]);
                        assert_eq!(arena.view(components[1]).nodes, [2, 3]);
                        assert_eq!(arena.node_state[3].graph, Some(components[1]));
                        assert!(arena.node_state[1].nears.contains(&2));
                        assert!(arena.node_state[2].nears.contains(&1));
                    }
                }
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            &arena.node_state[..3]
                .iter()
                .map(|node| node.graph)
                .collect::<Vec<_>>(),
            &[Some(root); 3]
        );
        assert_eq!(arena.node_state[3].graph, phases.last().copied());
        assert_ne!(arena.node_state[3].graph, Some(prior));
    }

    #[test]
    fn continuation_failures_and_panics_restore_split_owners_and_nears() {
        #[derive(PartialEq)]
        enum Phase {
            Local,
            Direct,
            Pack,
        }

        for (fail_at, panic_in_failure) in [
            (Phase::Local, false),
            (Phase::Direct, false),
            (Phase::Pack, false),
            (Phase::Local, true),
        ] {
            let (mut arena, prior) = fixture_for_local_lifetime();
            let root = arena.root();
            let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                visit_child_views(
                    &mut arena,
                    root,
                    Cancellation::None,
                    |_, _, _| {},
                    |arena, _, phase| {
                        let failing = match phase {
                            PlacementStep::Begin | PlacementStep::Single { .. } => false,
                            PlacementStep::Local { view, .. } => {
                                let is_extra = arena.view(view).nodes == [2, 3];
                                if is_extra {
                                    assert_eq!(arena.node_state[3].graph, Some(view));
                                    assert!(!arena.node_state[2].nears.contains(&1));
                                }
                                is_extra && fail_at == Phase::Local
                            }
                            PlacementStep::Direct { view, .. } => {
                                arena.view(view).nodes == [2, 3] && fail_at == Phase::Direct
                            }
                            PlacementStep::Pack { components } => {
                                assert_eq!(arena.node_state[3].graph, Some(components[1]));
                                assert!(arena.node_state[2].nears.contains(&1));
                                fail_at == Phase::Pack
                            }
                        };
                        if !failing {
                            return Ok(());
                        }
                        assert!(!panic_in_failure, "local continuation panic");
                        Err(Error::WorkLimit)
                    },
                )
            }));
            if panic_in_failure {
                assert!(failure.is_err());
            } else {
                assert_eq!(
                    failure.unwrap(),
                    Err(VisitError::Continuation(Error::WorkLimit))
                );
            }
            assert_eq!(arena.node_state[3].graph, Some(prior));
            assert!(
                arena.node_state[..3]
                    .iter()
                    .all(|node| node.graph == Some(root))
            );
            assert!(arena.node_state[1].nears.contains(&2));
            assert!(arena.node_state[2].nears.contains(&1));
        }
    }
}
