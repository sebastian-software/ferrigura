// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction_snapshot.go and
// internal/routing/{route_stage_guard,snapshot}.go.

use super::{
    EdgeEndpointLabels, EdgeLabelState, EdgeRouteMetadata, GraphArena, SequenceEdgeFacts,
    edge_routes::EdgeRoute, record_metadata::EdgeMetadata,
};
use crate::fast_hash::FastHashMap;
use crate::{Point, layout_graph::LayoutEdge};

pub(super) struct EdgeMutation {
    slot: usize,
    values: EdgeGeometryValues,
    route: Option<EdgeRoute>,
    working_backing: Option<*const Point>,
}

#[derive(Clone)]
pub(super) struct EdgeGeometryValues {
    edge: LayoutEdge,
    label: Option<EdgeLabelState>,
    endpoint_labels: Option<EdgeEndpointLabels>,
    columns: Option<[Option<usize>; 2]>,
    arrowheads: Option<[String; 2]>,
    metadata: Option<EdgeRouteMetadata>,
    sequence_facts: Option<SequenceEdgeFacts>,
    raw: Option<EdgeMetadata>,
}

impl EdgeMutation {
    pub(super) const fn slot(&self) -> usize {
        self.slot
    }

    pub(super) fn capture(arena: &mut GraphArena, slot: usize) -> Self {
        let route = arena.edge_routes.get_mut(&slot).map(|points| {
            let working = points.clone();
            std::mem::replace(points, working)
        });
        Self {
            slot,
            values: EdgeGeometryValues::capture(arena, slot),
            route,
            working_backing: arena.edge_routes.get(&slot).map(|route| route.as_ptr()),
        }
    }

    pub(super) fn commit(self, arena: &mut GraphArena) {
        if let Some(mut original) = self.route
            && let Some(points) = arena.edge_routes.get_mut(&self.slot)
            && self.working_backing == Some(points.as_ptr())
            && original.capacity() == points.capacity()
        {
            // An in-place operation retains the source backing when points
            // change or the route shrinks. A replacement stays a replacement.
            original.restore_contents(points);
            *points = original;
        }
    }

    pub(super) fn restore(self, arena: &mut GraphArena) {
        self.values.restore(arena, self.slot);
        if let Some(route) = &self.route {
            route.restore_source_points();
        }
        restore(&mut arena.edge_routes, self.slot, self.route);
    }
}

impl EdgeGeometryValues {
    pub(super) fn capture(arena: &GraphArena, slot: usize) -> Self {
        Self {
            edge: arena.ordered_graph.edges[slot].clone(),
            label: arena.edge_labels.get(&slot).copied(),
            endpoint_labels: arena.edge_endpoint_labels.get(&slot).copied(),
            columns: arena.edge_columns.get(&slot).copied(),
            arrowheads: arena.edge_arrowheads.get(&slot).cloned(),
            metadata: arena.edge_route_metadata.get(&slot).cloned(),
            sequence_facts: arena.sequence_edge_facts.get(&slot).copied(),
            raw: arena.graph_json_metadata.capture_edge(slot),
        }
    }

    pub(super) fn restore(self, arena: &mut GraphArena, slot: usize) {
        arena.ordered_graph.edges[slot] = self.edge;
        restore(&mut arena.edge_labels, slot, self.label);
        restore(&mut arena.edge_endpoint_labels, slot, self.endpoint_labels);
        restore(&mut arena.edge_columns, slot, self.columns);
        restore(&mut arena.edge_arrowheads, slot, self.arrowheads);
        restore(&mut arena.edge_route_metadata, slot, self.metadata);
        restore(&mut arena.sequence_edge_facts, slot, self.sequence_facts);
        arena.graph_json_metadata.restore_edge(slot, self.raw);
    }
}

fn restore<T>(map: &mut FastHashMap<usize, T>, slot: usize, value: Option<T>) {
    if let Some(value) = value {
        map.insert(slot, value);
    } else {
        map.remove(&slot);
    }
}
