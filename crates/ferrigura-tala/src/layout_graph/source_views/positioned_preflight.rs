// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/positioned_validation.go.

use std::collections::HashSet;

use super::{GraphArena, ViewId};
use crate::Error;
use crate::layout_graph::{MAX_EDGES, MAX_NODES};
use crate::limits::{Cancellation, MAX_POSITIONED_ROUTE_POINTS};

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

impl GraphArena {
    pub(crate) fn validate_source_positioned_selection(
        &self,
        view: ViewId,
        requested: &[usize],
        location: &'static str,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.validate_source_view(view, cancellation, location)
            .map_err(|error| error.into_layout_error())?;
        self.validate_positioned_routes(view, requested, cancellation)
    }

    fn validate_positioned_routes(
        &self,
        view: ViewId,
        requested: &[usize],
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        check(cancellation)?;
        let graph = self.view(view);
        if graph.nodes.len() > MAX_NODES
            || graph.edges.len() > MAX_EDGES
            || requested.len() > MAX_EDGES
        {
            return Err(Error::WorkLimit);
        }

        let mut count = 0usize;
        let mut check_context = || {
            count += 1;
            if count.is_multiple_of(64) {
                check(cancellation)?;
            }
            Ok(())
        };
        for &node in &graph.nodes {
            check_context()?;
            let state = self.node_state.get(node).ok_or(Error::InvalidGraph)?;
            if state.top_left.is_none()
                || state
                    .cluster
                    .is_some_and(|id| self.cluster_records[id.0].vessel.is_none())
                || state
                    .sequence
                    .is_some_and(|id| self.sequence_records[id.0].vessel.is_none())
            {
                return Err(Error::InvalidGraph);
            }
        }

        let mut validated = HashSet::with_capacity(graph.edges.len() + requested.len());
        let mut remaining = MAX_POSITIONED_ROUTE_POINTS;
        for edges in [graph.edges.as_slice(), requested] {
            let mut seen = HashSet::with_capacity(edges.len());
            for &slot in edges {
                check_context()?;
                let edge = self
                    .ordered_graph
                    .edges
                    .get(slot)
                    .ok_or(Error::InvalidGraph)?;
                if !seen.insert(slot) {
                    return Err(Error::InvalidGraph);
                }
                if !validated.insert(slot) {
                    continue;
                }
                if edge.from >= self.node_state.len() || edge.to >= self.node_state.len() {
                    return Err(Error::InvalidGraph);
                }
                let count = self.edge_routes.get(&slot).map_or(0, |points| points.len());
                remaining = remaining.checked_sub(count).ok_or(Error::WorkLimit)?;
                for _ in 0..count {
                    check_context()?;
                }
                let has_terminal_caption = self
                    .edge_endpoint_labels
                    .get(&slot)
                    .is_some_and(|labels| labels.size.iter().any(Option::is_some));
                if count < 2 && (edge.label.is_some() || has_terminal_caption) {
                    return Err(Error::InvalidGraph);
                }
            }
        }
        check(cancellation)
    }
}

fn check(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    Ok(())
}
