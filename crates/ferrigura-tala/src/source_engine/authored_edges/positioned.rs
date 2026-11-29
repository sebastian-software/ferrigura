// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{adapter,patch,selected_routes}.go.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{
    Error, Graph,
    layout_graph::{
        AuthoredEdge, AuthoredEdgeError, AuthoredObjectConstraints, AuthoredObjectError,
        AuthoredRouteState, AuthoredRouteUpdate, LayoutGraph, MAX_EDGES,
        source_views::{
            AuthoredStepNode, GraphArena, StepTheme,
            route_stage::{MAX_ROUTE_STAGE_WORK, OvgBuildLimits},
        },
    },
    limits::{Cancellation, WorkError, WorkGuard},
    positioned_routes::{RouteUpdate, source_positioned_route_updates},
};

mod board;
#[cfg(any(test, feature = "oracle-probes"))]
pub use board::{SourceBoardScenario, source_board_checkpoints};
mod font;
pub use font::{SourceAuthoredFontScenario, source_authored_font_checkpoints};
mod layout;
mod paint;
#[cfg(any(test, feature = "oracle-probes"))]
pub use layout::{AuthoredLayoutScenario, source_authored_layout_checkpoints};
pub use paint::{SourceAuthoredPaintScenario, source_authored_paint_checkpoints};

#[cfg(test)]
mod sql_port_tests;
#[cfg(test)]
mod tests;

/// Authored edge records and positioned objects with typed D2 metadata.
/// Detached endpoints stay owned here throughout the temporary native routing.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthoredPositionedGraph {
    graph: Graph,
    objects: Vec<AuthoredObjectConstraints>,
    edges: Vec<AuthoredEdge>,
    edge_order: Option<Vec<Option<usize>>>,
    #[serde(default)]
    root_level: i64,
    root_id: Option<String>,
    root_shape: Option<String>,
    #[serde(default)]
    root_canvas: bool,
    #[serde(default)]
    is_partial_layout: bool,
    #[serde(default)]
    board: board::BoardSettings,
    theme: Option<StepTheme>,
}

impl AuthoredPositionedGraph {
    /// Returns the current authored geometry for an edge handle.
    pub fn edge_route(&self, handle: usize) -> Option<AuthoredRouteState> {
        self.edges.get(handle).map(AuthoredEdge::source_route_state)
    }

    /// Reroutes selected authored edge handles. Column references and detached
    /// lifeline records remain available through binding and publication.
    ///
    /// # Errors
    /// Returns invalid authored input, unsupported geometry, exhausted work,
    /// or cancellation before publishing any edge update.
    pub fn route_selected(
        &mut self,
        requested: &[usize],
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        crate::recover_source_invariant("edge routing", || {
            check(cancellation)?;
            self.route(requested, cancellation)
        })
    }

    fn translate(&self, cancellation: Cancellation<'_>) -> Result<GraphArena, Error> {
        let graph = LayoutGraph::translate_with_cancellation(&self.graph, cancellation)?;
        let mut arena = GraphArena::from_layout_graph(graph);
        let root = arena.root();
        arena.view_mut(root).is_root_hierarchy = self.root_shape.as_deref() == Some("hierarchy");
        Ok(arena)
    }

    fn bind_source_paint(
        &self,
        arena: &mut GraphArena,
        order: &[Option<usize>],
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let view = arena.root();
        let nodes: Vec<_> = arena
            .view(view)
            .nodes
            .iter()
            .map(|&slot| {
                let node = &arena.ordered_graph.nodes[slot];
                let text = &self.graph.nodes[node.input_index].label;
                let step = arena.node_state[slot].is_sequence_step;
                let object = self.objects[node.input_index].geometry.as_ref();
                let authored = object.map_or_else(
                    || AuthoredStepNode {
                        step,
                        order: i64::try_from(node.input_index).expect("object count is bounded")
                            + 1,
                        ..Default::default()
                    },
                    |object| object.step_metadata(node.input_index, text, step),
                );
                (slot, authored)
            })
            .collect();
        let edges: Vec<_> = arena
            .view(view)
            .edges
            .iter()
            .map(|&slot| {
                let handle = order[slot].expect("attached edge order was validated");
                (slot, self.edges[handle].step_metadata())
            })
            .collect();
        arena.apply_source_step_metadata(view, &nodes, &edges, self.source_theme(), cancellation)
    }

    fn route(&mut self, requested: &[usize], cancellation: Cancellation<'_>) -> Result<(), Error> {
        let count = self
            .edge_order
            .as_ref()
            .map_or(self.graph.edges.len(), Vec::len);
        if count > MAX_EDGES || requested.len() > MAX_EDGES {
            return Err(Error::WorkLimit);
        }
        let default_order;
        let order = if let Some(order) = self.edge_order.as_deref() {
            order
        } else {
            default_order = (0..self.graph.edges.len()).map(Some).collect::<Vec<_>>();
            &default_order
        };
        let selected = requested_slots(order, requested)?;
        let guard = WorkGuard::new(cancellation, "RouteEdges", i64::MAX)
            .map_err(WorkError::into_layout_error)?;

        let mut arena = self.translate(cancellation)?;
        arena
            .apply_source_object_constraints(&self.objects, true, cancellation)
            .map_err(object_error)?;
        arena.bind_source_authored_node_ids(
            &self.objects,
            self.root_id.as_deref(),
            cancellation,
        )?;
        let detached = arena
            .bind_source_authored_edges(&self.objects, &self.edges, order, true, cancellation)
            .map_err(edge_error)?;
        self.bind_source_paint(&mut arena, order, cancellation)?;
        if selected.is_empty() {
            return guard.finish().map_err(WorkError::into_layout_error);
        }

        let destinations: HashMap<_, _> = detached
            .into_iter()
            .map(|binding| {
                (
                    order[binding.edge_slot].expect("binding was validated"),
                    arena.ordered_graph.nodes[binding.actor_slot].input_index,
                )
            })
            .collect();
        let output_slots: Vec<_> = order
            .iter()
            .map(|slot| slot.expect("binding was validated"))
            .collect();
        let refine = count <= 256
            && self.objects.len() <= 256
            && self
                .objects
                .iter()
                .all(AuthoredObjectConstraints::permits_route_refinement)
            && output_slots
                .iter()
                .all(|&slot| self.edges[slot].permits_route_refinement());
        let updates = source_positioned_route_updates(
            arena,
            &selected,
            &output_slots,
            refine,
            (OvgBuildLimits::default(), MAX_ROUTE_STAGE_WORK),
            &guard,
        )
        .map_err(|error| prefer_context_error(cancellation, error))?;
        let patch = RoutePatch::prepare(output_slots, updates, &destinations, cancellation)
            .map_err(|error| prefer_context_error(cancellation, error))?;
        patch.commit(self, cancellation)
    }
}

struct RoutePatch {
    order: Option<Vec<Option<usize>>>,
    updates: Vec<(usize, AuthoredRouteUpdate)>,
}

impl RoutePatch {
    fn prepare(
        handles: Vec<usize>,
        updates: Vec<RouteUpdate>,
        destinations: &HashMap<usize, usize>,
        cancellation: Cancellation<'_>,
    ) -> Result<Self, Error> {
        let mut by_handle = HashMap::with_capacity(updates.len());
        for update in updates {
            check(cancellation)?;
            if by_handle.insert(update.slot, update).is_some() {
                return Err(Error::InvalidGraph);
            }
        }
        let mut ordered = Vec::with_capacity(by_handle.len());
        for &handle in &handles {
            check(cancellation)?;
            if let Some(update) = by_handle.remove(&handle) {
                ordered.push((
                    handle,
                    AuthoredEdge::prepare_source_route_update(
                        update,
                        destinations.get(&handle).copied(),
                    ),
                ));
            }
        }
        if !by_handle.is_empty() {
            return Err(Error::InvalidGraph);
        }
        let order = (!handles.is_empty()).then(|| handles.into_iter().map(Some).collect());
        Ok(Self {
            order,
            updates: ordered,
        })
    }

    fn commit(
        self,
        input: &mut AuthoredPositionedGraph,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        commit_patch(cancellation, || self.apply(input))
    }

    fn apply(self, input: &mut AuthoredPositionedGraph) {
        for (slot, update) in self.updates {
            input.edges[slot].apply_source_route_update(update);
        }
        input.edge_order = self.order;
    }
}

fn commit_patch(cancellation: Cancellation<'_>, apply: impl FnOnce()) -> Result<(), Error> {
    check(cancellation)?;
    apply();
    Ok(())
}

fn check(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    Ok(())
}

fn prefer_context_error(cancellation: Cancellation<'_>, error: Error) -> Error {
    check(cancellation).err().unwrap_or(error)
}

fn requested_slots(order: &[Option<usize>], requested: &[usize]) -> Result<Vec<usize>, Error> {
    if requested.len() > order.len() {
        return Err(Error::InvalidGraph);
    }
    let by_handle: HashMap<_, _> = order
        .iter()
        .enumerate()
        .filter_map(|(slot, handle)| handle.map(|handle| (handle, slot)))
        .collect();
    let mut seen = HashSet::with_capacity(requested.len());
    requested
        .iter()
        .map(|handle| {
            if !seen.insert(handle) {
                return Err(Error::InvalidGraph);
            }
            by_handle.get(handle).copied().ok_or(Error::InvalidGraph)
        })
        .collect()
}

fn object_error(error: AuthoredObjectError) -> Error {
    match error {
        AuthoredObjectError::Cancelled => Error::Cancelled,
        AuthoredObjectError::SqlColumnCount | AuthoredObjectError::NearKeyDepth => Error::WorkLimit,
        _ => Error::InvalidGraph,
    }
}

fn edge_error(error: AuthoredEdgeError) -> Error {
    match error {
        AuthoredEdgeError::Cancelled => Error::Cancelled,
        AuthoredEdgeError::EdgeCount | AuthoredEdgeError::RoutePointCount => Error::WorkLimit,
        _ => Error::InvalidGraph,
    }
}

#[derive(Deserialize)]
pub struct AuthoredPositionedScenario {
    input: AuthoredPositionedGraph,
    requested: Vec<usize>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
struct RouteObservation {
    edges: Vec<AuthoredRouteState>,
    preserved: Vec<bool>,
}

/// Observes the final typed route records and preservation of original storage.
/// # Errors
/// Propagates authored input validation and positioned routing errors.
pub fn source_authored_positioned_checkpoints(
    input: Vec<AuthoredPositionedScenario>,
) -> Result<impl Serialize, Error> {
    input
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(mut scenario: AuthoredPositionedScenario) -> Result<RouteObservation, Error> {
    let original: Vec<_> = scenario
        .input
        .edges
        .iter()
        .map(AuthoredEdge::authored_storage_identity)
        .collect();
    scenario
        .input
        .route_selected(&scenario.requested, Cancellation::None)?;
    let edges = scenario
        .input
        .edges
        .iter()
        .map(AuthoredEdge::source_route_state)
        .collect();
    let preserved = scenario
        .input
        .edges
        .iter()
        .zip(original)
        .map(|(edge, previous)| edge.authored_storage_identity() == previous)
        .collect();
    Ok(RouteObservation { edges, preserved })
}
