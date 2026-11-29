// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::{GraphArena, SourceGraphRoute, SourceRouteGuard, ViewId};
use crate::Error;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::limits::Cancellation;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceGraphRoutingScenario {
    graph: TreePreprocessInput,
    force_reroute: bool,
    previously_completed: bool,
}

#[derive(Serialize)]
struct Component {
    nodes: Vec<i64>,
    edges: Vec<i64>,
    nearby: Vec<i64>,
    cell: String,
}

#[derive(Serialize)]
struct Observation {
    complete: Option<bool>,
    components: Vec<Component>,
    owners: Vec<bool>,
}

/// Observes the ordered input to each OVG build and route-complete transition.
/// # Errors
/// Returns an error for malformed diagnostic inputs.
pub fn source_graph_routing_checkpoints(
    cases: Vec<SourceGraphRoutingScenario>,
) -> Result<impl Serialize, Error> {
    cases
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: SourceGraphRoutingScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let root = arena.root();
    let mut components = Vec::new();
    let complete = arena.route_source_graph(
        root,
        SourceGraphRoute {
            force_reroute: input.force_reroute,
            previously_completed: input.previously_completed,
        },
        Cancellation::None,
        |_| {
            Ok(
                |arena: &mut GraphArena,
                 view: ViewId,
                 nearby: &[usize],
                 _: &mut SourceRouteGuard<'_>| {
                    let graph = arena.view(view);
                    let node_id = |&node: &usize| arena.ordered_graph.nodes[node].id;
                    components.push(Component {
                        nodes: graph.nodes.iter().map(node_id).collect(),
                        edges: graph
                            .edges
                            .iter()
                            .map(|&edge| arena.ordered_graph.edges[edge].id)
                            .collect(),
                        nearby: nearby.iter().map(node_id).collect(),
                        cell: format!("{:016x}", graph.cell_size.to_bits()),
                    });
                    Ok(())
                },
            )
        },
    );
    Ok(Observation {
        complete: complete.ok(),
        components,
        owners: arena
            .node_state
            .iter()
            .map(|node| node.graph == Some(root))
            .collect(),
    })
}
