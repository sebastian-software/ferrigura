// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, you can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/packing/guard.go.

use crate::layout_graph::LayoutGraph;
use crate::limits::{WorkError, WorkGuard};
use crate::{EdgeGeometry, Error};

#[cfg(test)]
pub(super) mod tests;

/// Checks the graph-wide packing preflight. Both endpoints must own every
/// edge once, including routes that cross container scopes. A self-loop is
/// owned once. The stage can use routed geometry only when every edge has a
/// complete path.
pub(crate) fn validate(
    graph: &LayoutGraph,
    routes: &[EdgeGeometry],
    work: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    if graph.edges.len() != routes.len() {
        return Err(Error::InvalidGraph);
    }

    // Node and edge slots replace Go pointer ownership. Each traversed slot
    // and route point is still charged in the reference inventory order.
    for _ in &graph.nodes {
        work.step().map_err(WorkError::into_layout_error)?;
    }
    let mut routed_edges = 0;
    for (edge, route) in graph.edges.iter().zip(routes) {
        work.step().map_err(WorkError::into_layout_error)?;
        if edge.from >= graph.nodes.len() || edge.to >= graph.nodes.len() {
            return Err(Error::InvalidGraph);
        }
        match route.points.len() {
            0 => continue,
            1 => return Err(Error::InvalidGraph),
            _ => {}
        }
        for _ in &route.points {
            work.step().map_err(WorkError::into_layout_error)?;
        }
        routed_edges += 1;
    }
    if routed_edges != 0 && routed_edges != routes.len() {
        return Err(Error::InvalidGraph);
    }

    let mut seen = vec![[false; 2]; graph.edges.len()];
    for (node, entry) in graph.nodes.iter().enumerate() {
        for &slot in &entry.incident_edges {
            work.step().map_err(WorkError::into_layout_error)?;
            let edge = graph.edges.get(slot).ok_or(Error::InvalidGraph)?;
            let side = if edge.from == node {
                0
            } else if edge.to == node {
                1
            } else {
                return Err(Error::InvalidGraph);
            };
            if std::mem::replace(&mut seen[slot][side], true) {
                return Err(Error::InvalidGraph);
            }
        }
    }
    for (edge, [source, target]) in graph.edges.iter().zip(seen) {
        if !source || (edge.from != edge.to && !target) {
            return Err(Error::InvalidGraph);
        }
    }
    work.finish().map_err(WorkError::into_layout_error)?;
    Ok(routed_edges != 0)
}

pub(super) fn spend(work: &mut WorkGuard<'_>, count: usize) -> Result<(), Error> {
    let count = i64::try_from(count).map_err(|_| Error::WorkLimit)?;
    if count == 1 {
        work.step().map_err(WorkError::into_layout_error)?;
    } else if count != 0 {
        work.add(count).map_err(WorkError::into_layout_error)?;
    }
    Ok(())
}
