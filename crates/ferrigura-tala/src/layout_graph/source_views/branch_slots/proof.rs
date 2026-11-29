// SPDX-License-Identifier: MPL-2.0

use std::{cell::Cell, collections::HashMap};

use serde::{Deserialize, Serialize};

use super::{AuthoredPresentation, Cancellation, Error, GraphArena, NodePresentation};
use crate::layout_graph::source_views::{
    EdgeEndpointLabels, EdgeRouteMetadata, HierarchyId, HierarchyView,
    combine::proof::CombineSubgraphScenario,
};
use crate::{Point, limits::CancelReason};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceBranchSlotsScenario {
    graph: CombineSubgraphScenario,
    authored_order: Vec<usize>,
    levels: Vec<Option<[usize; 2]>>,
    capacities: Vec<usize>,
    #[serde(default)]
    presentations: Vec<(usize, NodePresentation)>,
    #[serde(default)]
    decorated_edges: Vec<usize>,
    #[serde(default)]
    edge_metadata: Vec<SelectedEdgeMetadata>,
    #[serde(default)]
    cancel_at: usize,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SelectedEdgeMetadata {
    invisible: bool,
    curve: bool,
    stroke_width: Option<String>,
    border_radius: Option<String>,
    columns: [Option<usize>; 2],
    arrow_cap: [Option<[f64; 2]>; 2],
}

struct Prepared {
    authored: GraphArena,
    selected: GraphArena,
    presentation: AuthoredPresentation,
    owners: HashMap<*const Point, usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Drawing {
    status: &'static str,
    polls: usize,
    positions: Vec<(Option<[String; 2]>, u64)>,
    routes: Vec<Route>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Route {
    points: Vec<[String; 2]>,
    capacity: usize,
    original_edge: Option<usize>,
}

/// Observes physical slot and backing reassignment on measured branches.
///
/// # Errors
/// Returns an error for malformed witness metadata.
pub fn source_branch_slots_checkpoints(
    inputs: Vec<SourceBranchSlotsScenario>,
) -> Result<impl Serialize, Error> {
    inputs
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn prepare(input: SourceBranchSlotsScenario) -> Result<Prepared, Error> {
    let (mut authored, _) = input.graph.arena()?;
    let (mut selected, _) = input.graph.arena()?;
    if selected.node_state.len() != input.levels.len()
        || selected.edge_routes.len() != input.capacities.len()
        || selected.node_state.len() != input.authored_order.len()
    {
        return Err(Error::InvalidGraph);
    }
    for (index, slot) in input.authored_order.into_iter().enumerate() {
        authored.ordered_graph.nodes[slot].input_index = index;
    }
    install_hierarchies(&mut selected, input.levels);
    let mut owners = HashMap::new();
    for (slot, capacity) in input.capacities.into_iter().enumerate() {
        let original = selected
            .edge_routes
            .remove(&slot)
            .ok_or(Error::InvalidGraph)?;
        if original.len() > capacity {
            return Err(Error::InvalidGraph);
        }
        let mut route = Vec::with_capacity(capacity);
        route.extend(original);
        if capacity > 0 {
            owners.insert(route.as_ptr(), slot);
        }
        selected.edge_routes.insert(slot, route);
    }
    for (edge, metadata) in input.edge_metadata.into_iter().enumerate() {
        install_edge_metadata(&mut selected, edge, metadata);
    }
    let presentation = AuthoredPresentation {
        nodes: input
            .presentations
            .into_iter()
            .map(|(slot, flags)| (authored.ordered_graph.nodes[slot].id, flags))
            .collect(),
        decorated_edges: input
            .decorated_edges
            .into_iter()
            .map(|slot| authored.ordered_graph.edges[slot].id)
            .collect(),
    };
    Ok(Prepared {
        authored,
        selected,
        presentation,
        owners,
    })
}

fn observe(input: SourceBranchSlotsScenario) -> Result<Drawing, Error> {
    let cancel_at = input.cancel_at;
    let Prepared {
        authored,
        mut selected,
        presentation,
        owners,
    } = prepare(input)?;
    let count = Cell::new(0);
    let poll = || {
        let step = count.get() + 1;
        count.set(step);
        (cancel_at != 0 && step >= cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&poll);
    let result = if presentation.nodes.is_empty() && presentation.decorated_edges.is_empty() {
        selected.order_source_branch_slots(&authored, cancellation)
    } else {
        selected.order_branch_slots(&authored, &presentation, cancellation)
    };
    let status = match result {
        Ok(()) => "ok",
        Err(Error::Cancelled) => "cancelled",
        Err(error) => return Err(error),
    };
    Ok(Drawing {
        status,
        polls: count.get(),
        positions: selected
            .node_state
            .iter()
            .map(|node| {
                (
                    node.top_left.map(|p| [p.x, p.y].map(bits)),
                    node.position_identity,
                )
            })
            .collect(),
        routes: (0..selected.ordered_graph.edges.len())
            .map(|slot| {
                let route = &selected.edge_routes[&slot];
                Route {
                    points: route
                        .iter()
                        .map(|point| [point.x, point.y].map(bits))
                        .collect(),
                    capacity: route.capacity(),
                    original_edge: owners.get(&route.as_ptr()).copied(),
                }
            })
            .collect(),
    })
}

fn install_edge_metadata(arena: &mut GraphArena, edge: usize, metadata: SelectedEdgeMetadata) {
    arena.ordered_graph.edges[edge].is_curve = metadata.curve;
    arena.ordered_graph.edges[edge].border_radius = metadata.border_radius;
    arena.edge_route_metadata.insert(
        edge,
        EdgeRouteMetadata {
            appearance: crate::ovg_seed::flat_search::Appearance {
                stroke_width: metadata.stroke_width,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    arena.edge_endpoint_labels.insert(
        edge,
        EdgeEndpointLabels {
            size: metadata.arrow_cap,
            ..Default::default()
        },
    );
    arena.edge_columns.insert(edge, metadata.columns);
    arena.sequence_edge_facts.entry(edge).or_default().invisible = metadata.invisible;
}

fn install_hierarchies(arena: &mut GraphArena, levels: Vec<Option<[usize; 2]>>) {
    let count = levels
        .iter()
        .flatten()
        .map(|[id, _]| id + 1)
        .max()
        .unwrap_or_default();
    arena.hierarchy_records = vec![HierarchyView::default(); count];
    for (node, level) in levels.into_iter().enumerate() {
        arena.node_state[node].position_identity = u64::try_from(node + 1).unwrap();
        if let Some([id, rank]) = level {
            arena.node_state[node].hierarchy = Some(HierarchyId(id));
            let hierarchy = &mut arena.hierarchy_records[id];
            hierarchy.levels.insert(node, rank);
            hierarchy.level_count = hierarchy.level_count.max(rank + 1);
        }
    }
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

#[cfg(test)]
mod tests;
