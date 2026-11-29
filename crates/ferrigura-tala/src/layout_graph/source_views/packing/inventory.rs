// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/guard.go.

use std::collections::{HashMap, HashSet};

use super::{Error, GraphArena, ViewId, WorkError, WorkGuard, finish, step};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PackingInventory {
    pub(crate) routes_placed: bool,
    pub(crate) incident_routes: Vec<usize>,
}

impl GraphArena {
    /// Validates both live incidence inventories and determines whether every
    /// graph edge has a complete route. Scoped descendants include group members.
    pub(crate) fn source_packing_inventory(
        &self,
        view: ViewId,
        root: Option<usize>,
        work: &mut WorkGuard<'_>,
    ) -> Result<PackingInventory, Error> {
        let descendants = if let Some(root) = root {
            self.all_descendants_with_work(view, Some(root), true, work)
                .map_err(WorkError::into_layout_error)?
        } else {
            self.view(view).nodes.clone()
        };
        let affected = root.into_iter().chain(descendants).collect::<Vec<_>>();
        let mut expected = HashMap::<usize, HashSet<usize>>::with_capacity(affected.len());
        for &node in &affected {
            step(work)?;
            if self.node_state.get(node).and_then(|state| state.graph) != Some(view)
                || expected.insert(node, HashSet::new()).is_some()
            {
                return Err(Error::InvalidGraph);
            }
        }

        let mut seen_edges = HashSet::new();
        let mut routed = 0;
        let mut incident_routes = Vec::new();
        let edges = &self.view(view).edges;
        for &slot in edges {
            step(work)?;
            let edge = self
                .ordered_graph
                .edges
                .get(slot)
                .ok_or(Error::InvalidGraph)?;
            let endpoints = [edge.from, edge.to];
            for node in endpoints {
                if self.node_state.get(node).and_then(|state| state.graph) != Some(view) {
                    return Err(Error::InvalidGraph);
                }
            }
            let mut relevant = false;
            for node in endpoints {
                if let Some(expected) = expected.get_mut(&node) {
                    expected.insert(slot);
                    relevant = true;
                }
            }
            if relevant && !seen_edges.insert(slot) {
                return Err(Error::InvalidGraph);
            }
            let points = self
                .edge_routes
                .get(&slot)
                .map_or(&[][..], |points| points.as_slice());
            match points.len() {
                0 => continue,
                1 => return Err(Error::InvalidGraph),
                _ => {}
            }
            let nulls = self.graph_json_metadata.null_route_points(slot);
            for point in 0..points.len() {
                step(work)?;
                if nulls.is_some_and(|nulls| nulls.contains(&point)) {
                    return Err(Error::InvalidGraph);
                }
            }
            routed += 1;
            if root.is_some_and(|root| endpoints.contains(&root)) {
                incident_routes.push(slot);
            }
        }
        if routed != 0 && routed != edges.len() {
            return Err(Error::InvalidGraph);
        }
        for node in affected {
            let expected = expected.get_mut(&node).expect("affected node recorded");
            for &edge in &self.ordered_graph.nodes[node].incident_edges {
                step(work)?;
                if !expected.remove(&edge) {
                    return Err(Error::InvalidGraph);
                }
            }
            if !expected.is_empty() {
                return Err(Error::InvalidGraph);
            }
        }
        finish(work)?;
        Ok(PackingInventory {
            routes_placed: routed != 0,
            incident_routes,
        })
    }
}
