// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/placement/node_placement.go.

use std::collections::HashMap;

use serde::Serialize;

use super::fitting::{fit, position_children};
use super::leaf::{LocalInputs, place_children};
use super::orientation::{OrientationTrial, orient_source_interior};
use super::{FittedContainer, Herds, MAX_NEAR_WORK, PlacedBody, ScopePlan, Visit, assign_nears};
use crate::layout_graph::LayoutGraph;
use crate::sizeless::HerdFence;
use crate::{Error, Graph};

#[derive(Serialize)]
pub(in crate::layout_graph) struct PlacedScope {
    pub container: Option<FittedContainer>,
    pub nodes: Vec<PlacedBody>,
}

pub(in crate::layout_graph) struct PlacedWorkspace {
    pub scopes: Vec<PlacedScope>,
    pub nears: Vec<Vec<usize>>,
    pub herd_fences: Vec<Option<HerdFence>>,
}

pub(in crate::layout_graph) fn place_all(
    input: &Graph,
    graph: &LayoutGraph,
    seed: i64,
    orientation: &mut OrientationTrial,
) -> Result<PlacedWorkspace, Error> {
    if graph.nodes.len() <= 1 || graph.edges.iter().any(|edge| edge.from == edge.to) {
        return Err(Error::UnsupportedGraph);
    }
    let topology = graph.tree_preprocess()?;
    let plan = ScopePlan::for_topology(graph, &topology, false)?;
    let node_slots: HashMap<_, _> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    let edge_slots: HashMap<_, _> = graph
        .edges
        .iter()
        .enumerate()
        .map(|(slot, edge)| (edge.id, slot))
        .collect();
    let mut near_work = MAX_NEAR_WORK;
    let common_uncles =
        super::common_uncle::common_uncle_siblings(graph, &topology, &mut near_work)?;
    let mut herds = Herds::new(graph, &node_slots, &[])?;
    let mut projected = graph.clone();
    let mut interiors = HashMap::<_, Vec<PlacedBody>>::new();
    let mut placed = Vec::new();
    let mut global_nears = vec![Vec::new(); graph.nodes.len()];
    let mut herd_fences = vec![None; graph.nodes.len()];
    for visit in plan.visits() {
        let Visit::Place { slot, parent } = visit else {
            continue;
        };
        let scope = &plan.scopes[slot];
        let inherited = plan.inherited(parent);
        let nears = assign_nears(graph, &node_slots, scope, inherited, &mut near_work)?;
        herds.assign(scope, inherited, &mut near_work)?;
        for edge in &scope.edges {
            let projection = &mut projected.edges[edge_slots[&edge.id]];
            projection.from = node_slots[&edge.from];
            projection.to = node_slots[&edge.to];
        }
        let local = LocalInputs {
            input,
            graph: &projected,
            authored: graph,
            node_slots: &node_slots,
            edge_slots: &edge_slots,
            interiors: &interiors,
            common_uncles: &common_uncles,
        };
        let direct = place_children(&local, scope, &nears, &herds, seed, orientation)?;
        for hint in nears {
            global_nears[node_slots[&hint.id]]
                .extend(hint.nears.iter().map(|near| node_slots[near]));
        }
        for (id, fence) in direct.fences {
            herd_fences[node_slots[&id]] = fence;
        }
        let mut nodes = Vec::new();
        for frame in direct.bodies {
            if let Some(interior) = direct
                .mirrored
                .get(&frame.id)
                .or_else(|| interiors.get(&frame.id))
            {
                let mut contents = interior.clone();
                position_children(&projected, &node_slots, &frame, &mut contents)?;
                nodes.push(frame);
                nodes.extend(contents);
            } else {
                nodes.push(frame);
            }
        }
        orient_source_interior(&local, scope, inherited, &herds, &mut nodes, orientation)?;
        let mut container = None;
        if let Some(id) = scope.container {
            let slot = node_slots[&id];
            let fitted = fit(&projected, &node_slots, slot, &nodes)?;
            projected.nodes[slot].width = fitted.width;
            projected.nodes[slot].height = fitted.height;
            herds.complete_fitted(&fitted);
            interiors.insert(id, nodes.clone());
            container = Some(fitted);
        }
        placed.push(PlacedScope { container, nodes });
    }
    Ok(PlacedWorkspace {
        scopes: placed,
        nears: global_nears,
        herd_fences,
    })
}
