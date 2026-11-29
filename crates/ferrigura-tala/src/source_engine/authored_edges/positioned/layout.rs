// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{layout,patch}.go.

use std::collections::HashSet;

use serde_json::Value;

use super::{AuthoredPositionedGraph, check, commit_patch, edge_error, object_error};
use crate::layout_graph::{
    AuthoredEdge, AuthoredObjectConstraints, AuthoredObjectState, AuthoredObjectUpdate,
    AuthoredRouteUpdate, MAX_EDGES, source_views::GraphArena,
};
use crate::limits::{CancelReason, Cancellation};
use crate::seed_selection::SeedPlan;
use crate::source_engine::{
    ordinary_seed::{LayoutScope, SeedTrials, refine_selection, run_local_seeds},
    projection::SourceLayoutBindings,
};
use crate::{Error, Options};

#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{AuthoredLayoutScenario, source_authored_layout_checkpoints};

impl AuthoredPositionedGraph {
    /// Returns the current geometry of an authored object handle.
    pub fn object_layout(&self, handle: usize) -> Option<AuthoredObjectState> {
        self.objects
            .get(handle)?
            .geometry
            .as_ref()
            .map(|obj| obj.authored_layout_state())
    }

    /// Runs native TALA and commits its result to the original authored records.
    ///
    /// # Errors
    /// Returns any option, input, result, work, or cancellation error before
    /// updating a host object or edge.
    pub fn layout(
        &mut self,
        graph_seeds: Option<&Value>,
        options: &Options,
        cancelled: impl Fn() -> bool + Sync,
    ) -> Result<(), Error> {
        crate::recover_source_invariant("layout", || {
            let poll = || cancelled().then_some(CancelReason::Cancelled);
            let cancellation = Cancellation::Signal(&poll);
            check(cancellation)?;
            let plan =
                SeedPlan::from_options(graph_seeds, options).map_err(Error::InvalidOptions)?;
            let update = self.layout_update(&plan, &cancelled, cancellation);
            self.apply_layout_attempt(update, cancellation)
        })
    }

    fn apply_layout_attempt(
        &mut self,
        update: Result<LayoutUpdate, Error>,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        check(cancellation)?;
        update?.commit(self, cancellation)
    }

    fn layout_update(
        &self,
        plan: &SeedPlan,
        cancelled: impl Fn() -> bool + Sync,
        cancellation: Cancellation<'_>,
    ) -> Result<LayoutUpdate, Error> {
        let (arena, edges) = self.bind_layout(cancellation)?;
        let bindings = SourceLayoutBindings::new(&self.graph, &arena.ordered_graph)?;
        let refine = !edges.handles.is_empty()
            && edges.handles.len() <= 256
            && self.objects.len() <= 256
            && self
                .objects
                .iter()
                .all(AuthoredObjectConstraints::permits_route_refinement)
            && edges
                .handles
                .iter()
                .all(|&handle| self.edges[handle].permits_route_refinement());
        let selected = run_local_seeds(&arena, plan, cancelled, |_, _| {})?;
        let scope = if self.root_level == 0 && !self.is_partial_layout {
            LayoutScope::Whole {
                centered_branches: !self.root_canvas
                    && self.objects.iter().all(|object| !object.has_grid),
            }
        } else {
            LayoutScope::Partial
        };
        let (selected, _) = refine_selection(
            refine,
            scope,
            &arena,
            selected,
            SeedTrials::Placement,
            cancellation,
        )?;
        let result = selected.result.candidate;
        self.prepare_layout_patch(
            &bindings,
            &result.workspace.arena,
            &result.consumed_sequence_edges,
            edges,
            cancellation,
        )
    }

    fn bind_layout(
        &self,
        cancellation: Cancellation<'_>,
    ) -> Result<(GraphArena, EdgeBindings), Error> {
        let default_order;
        let order = if let Some(order) = self.edge_order.as_deref() {
            order
        } else {
            default_order = (0..self.graph.edges.len()).map(Some).collect::<Vec<_>>();
            &default_order
        };
        if order.len() > MAX_EDGES {
            return Err(Error::WorkLimit);
        }
        if self.objects.iter().any(|object| object.geometry.is_none()) {
            return Err(Error::InvalidGraph);
        }
        let mut arena = self.translate(cancellation)?;
        arena
            .apply_source_object_constraints(&self.objects, false, cancellation)
            .map_err(object_error)?;
        arena.bind_source_authored_node_ids(
            &self.objects,
            self.root_id.as_deref(),
            cancellation,
        )?;
        let detached = arena
            .bind_source_authored_edges(&self.objects, &self.edges, order, false, cancellation)
            .map_err(edge_error)?;
        self.bind_source_paint(&mut arena, order, cancellation)?;
        if self.has_plain_text_loop(order) {
            let node = &mut arena.ordered_graph.nodes[0];
            node.desired_width = Some(node.width);
            node.desired_height = Some(node.height);
        }
        let handles: Vec<_> = order
            .iter()
            .map(|handle| handle.expect("edge binding already validated"))
            .collect();
        let destinations = detached
            .into_iter()
            .map(|binding| {
                (
                    handles[binding.edge_slot],
                    arena.ordered_graph.nodes[binding.actor_slot].input_index,
                )
            })
            .collect();
        Ok((
            arena,
            EdgeBindings {
                handles,
                destinations,
            },
        ))
    }

    // D2 b463ea5, d2talalayout/seedgraph.go: a plain lone text loop keeps the
    // measured size as a desired box before the input is shared across seeds.
    fn has_plain_text_loop(&self, edge_order: &[Option<usize>]) -> bool {
        let ([object], [Some(edge)], [node]) = (
            self.objects.as_slice(),
            edge_order,
            self.graph.nodes.as_slice(),
        ) else {
            return false;
        };
        self.root_level == 0
            && !self.is_partial_layout
            && self.root_shape.as_deref() != Some("hierarchy")
            && !node.label.is_empty()
            && crate::layout_graph::source_views::plain_caption_spacing(&node.label)
            && object.left.is_none()
            && object.top.is_none()
            && object.width.is_none()
            && object.height.is_none()
            && object
                .geometry
                .as_ref()
                .is_some_and(|geometry| geometry.is_plain_loop_text())
            && self.edges[*edge].is_plain_loop_on(0)
    }

    fn prepare_layout_patch(
        &self,
        bindings: &SourceLayoutBindings<'_>,
        result: &GraphArena,
        consumed: &HashSet<i64>,
        bindings_edges: EdgeBindings,
        cancellation: Cancellation<'_>,
    ) -> Result<LayoutUpdate, Error> {
        let (layout, retain) =
            bindings.project_authored_patch(result, result.root(), consumed, cancellation)?;
        let objects = self
            .objects
            .iter()
            .zip(layout.nodes)
            .map(|(object, node)| {
                check(cancellation)?;
                let geometry = object.geometry.as_ref().ok_or(Error::InvalidGraph)?;
                Ok(geometry.prepare_layout_update(node))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let handles: Vec<_> = bindings_edges
            .handles
            .into_iter()
            .zip(&retain)
            .filter_map(|(handle, &retain)| retain.then_some(handle))
            .collect();
        let mut edges = Vec::with_capacity(handles.len());
        for (handle, edge) in handles.iter().copied().zip(layout.edges) {
            check(cancellation)?;
            let (update, size) = AuthoredEdge::prepare_source_layout_update(edge);
            edges.push((handle, update, size));
        }
        let order = (!handles.is_empty()).then(|| handles.into_iter().map(Some).collect());
        Ok(LayoutUpdate {
            objects,
            edges,
            destinations: bindings_edges.destinations,
            retain,
            order,
        })
    }
}

struct EdgeBindings {
    handles: Vec<usize>,
    destinations: Vec<(usize, usize)>,
}

struct LayoutUpdate {
    objects: Vec<AuthoredObjectUpdate>,
    edges: Vec<(usize, AuthoredRouteUpdate, Option<[i64; 2]>)>,
    destinations: Vec<(usize, usize)>,
    retain: Vec<bool>,
    order: Option<Vec<Option<usize>>>,
}

impl LayoutUpdate {
    fn commit(
        self,
        graph: &mut AuthoredPositionedGraph,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        commit_patch(cancellation, || {
            for (object, update) in graph.objects.iter_mut().zip(self.objects) {
                object
                    .geometry
                    .as_mut()
                    .expect("object was validated before commit")
                    .apply_layout_update(update);
            }
            for (handle, update, size) in self.edges {
                graph.edges[handle].apply_source_layout_update((update, size));
            }
            for (handle, slot) in self.destinations {
                graph.edges[handle].attach_source_destination(slot);
            }
            let mut retain = self.retain.into_iter();
            graph.graph.edges.retain(|_| {
                retain
                    .next()
                    .expect("edge ordering was validated before commit")
            });
            graph.edge_order = self.order;
        })
    }
}
