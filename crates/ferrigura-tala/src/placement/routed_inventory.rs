// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, you can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/packing/guard.go.

use crate::layout_graph::LayoutGraph;
use crate::{EdgeGeometry, Error, MAX_EDGES, MAX_NODES};

#[cfg(test)]
pub(super) mod tests;

const MAX_WORK: usize = (MAX_NODES + MAX_EDGES) * 1024;

/// Checks the graph-wide packing preflight. Both endpoints must own every
/// edge once, including routes that cross container scopes. A self-loop is
/// owned once. The stage can use routed geometry only when every edge has a
/// complete path.
pub(crate) fn validate(graph: &LayoutGraph, routes: &[EdgeGeometry]) -> Result<(), Error> {
    if graph.edges.len() != routes.len() {
        return Err(Error::InvalidGraph);
    }

    let mut work = MAX_WORK;
    let mut routed_edges = 0;
    for route in routes {
        spend(&mut work, 1 + route.points.len())?;
        match route.points.len() {
            0 => {}
            1 => return Err(Error::InvalidGraph),
            _ => routed_edges += 1,
        }
    }
    if routed_edges != 0 && routed_edges != routes.len() {
        return Err(Error::InvalidGraph);
    }

    spend(&mut work, graph.nodes.len())?;
    let mut seen = vec![[false; 2]; graph.edges.len()];
    for (node, entry) in graph.nodes.iter().enumerate() {
        for &slot in &entry.incident_edges {
            spend(&mut work, 1)?;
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
    Ok(())
}

pub(super) fn spend(work: &mut usize, count: usize) -> Result<(), Error> {
    *work = work.checked_sub(count).ok_or(Error::WorkLimit)?;
    Ok(())
}
