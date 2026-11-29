// SPDX-License-Identifier: MPL-2.0
// Source case: D2 b463ea5, internal/layoutgraph/preflight_hints_test.go.

use super::{Cancellation, GraphArena, PreflightError};
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::{
    NodeState, snapshot::placement_transaction::prefilter_graph,
};

fn detached(graph: &mut GraphArena, id: i64) -> usize {
    let slot = graph.node_state.len();
    let mut body = graph.ordered_graph.nodes[0].clone();
    body.id = id;
    body.input_index = slot;
    body.parent = None;
    body.children.clear();
    body.incident_edges.clear();
    body.width = 10.0;
    body.height = 10.0;
    body.label = None;
    body.fixed_top_left = None;
    body.packing_decoration = Default::default();
    graph.node_state.push(NodeState::default());
    graph.ordered_graph.nodes.push(body);
    slot
}

#[test]
fn source_engine_preflight_hints_match_shared_map_validation() {
    let mut failures = 0;
    for seed in 1..=3_000 {
        let mut random = GoRand::new(seed);
        let mut graph = prefilter_graph(&mut random);
        let root = graph.root();
        let subgraph = graph.new_view();
        let node_count = graph.view(root).nodes.len();
        let nodes: Vec<_> = graph
            .view(root)
            .nodes
            .iter()
            .copied()
            .filter(|_| random.int31n(2) == 0)
            .collect();
        let edges: Vec<_> = graph
            .view(root)
            .edges
            .iter()
            .copied()
            .filter(|_| random.int31n(2) == 0)
            .collect();
        graph.view_mut(subgraph).nodes = nodes;
        graph.view_mut(subgraph).edges = edges;
        let mutation = random.int31n(8);
        match mutation {
            0 => {
                let [a, b] = std::array::from_fn(|_| random.int31n(node_count));
                graph.ordered_graph.nodes[a].parent = Some(b);
                graph.ordered_graph.nodes[b].parent = Some(a);
            }
            1 => {
                let node = graph.view(root).nodes[random.int31n(node_count)];
                graph.view_mut(root).nodes.push(node);
            }
            2 if !graph.view(root).edges.is_empty() => {
                let edge = graph.view(root).edges[random.int31n(graph.view(root).edges.len())];
                graph.ordered_graph.edges[edge].to = detached(&mut graph, 9_000);
            }
            3 => {
                let node = random.int31n(node_count);
                graph.ordered_graph.nodes[node]
                    .incident_edges
                    .push(usize::MAX);
            }
            4 => {
                let mut node = random.int31n(node_count);
                let mut depth = 0;
                while depth < 3 + random.int31n(400) {
                    let parent = detached(&mut graph, 10_000 + i64::try_from(depth).unwrap());
                    graph.ordered_graph.nodes[node].parent = Some(parent);
                    node = parent;
                    depth += 1;
                }
            }
            5 => graph.view_mut(root).nodes.push(usize::MAX),
            _ => {}
        }
        let order = if random.int31n(2) == 0 {
            [subgraph, root, subgraph, root]
        } else {
            [root, subgraph, root, subgraph]
        };
        let mut observed = Vec::new();
        for view in order {
            let hinted = graph.validate_source_view(view, Cancellation::None, "test");
            let mapped = graph.validate_shared_source_view(view, Cancellation::None, "test");
            assert_eq!(
                hinted, mapped,
                "seed {seed}, mutation {mutation}, view {view:?}"
            );
            failures += usize::from(hinted.is_err());
            observed.push(match hinted {
                Ok(()) => "accepted",
                Err(PreflightError::Cycle("container parent")) => "container parent cycle",
                Err(PreflightError::Cycle("effective container parent")) => {
                    "effective parent cycle"
                }
                Err(PreflightError::Cycle("ancestry parent")) => "ancestry parent cycle",
                Err(PreflightError::Depth("container parent")) => "container parent depth",
                Err(PreflightError::Depth("effective container parent")) => {
                    "effective parent depth"
                }
                Err(PreflightError::Depth("ancestry parent")) => "ancestry parent depth",
                Err(PreflightError::MissingRecord("cluster vessel")) => "missing cluster",
                Err(PreflightError::MissingRecord("node")) => "nil graph node",
                Err(PreflightError::MissingRecord("edge")) => "nil node edge",
                Err(error) => panic!("seed {seed}, mutation {mutation}, view {view:?}: {error:?}"),
            });
        }
        println!(
            "TALA_SOURCE_GRAPH_HINTS {}",
            serde_json::json!([
                "preflight hints",
                seed,
                mutation,
                order[0] == subgraph,
                observed
            ])
        );
    }
    assert_ne!(failures, 0);
}
