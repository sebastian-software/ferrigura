// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/lifecycle_reset_test.go.

use serde::Serialize;
use serde_json::json;

use crate::Error;
use crate::go_rand::GoRand;
use crate::layout_graph::{
    source_clusters::stage::add_clusters, source_trees::source_fixture, source_views::GraphArena,
};
use crate::limits::{Cancellation, WorkError, WorkGuard};

const COUNTS: [usize; 4] = [1, 2, 10, 100];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Relayout {
    count: usize,
    graph: String,
    retired: bool,
}

/// Captures the native AddClusters, Cleanup and ResetClusters relayout sequence.
/// # Errors
/// Returns an error if the source fixture or topology cannot be laid out or encoded.
pub fn source_reset_clusters_relayout_checkpoints() -> Result<impl Serialize, Error> {
    COUNTS.into_iter().map(run).collect::<Result<Vec<_>, _>>()
}

fn run(count: usize) -> Result<Relayout, Error> {
    let mut arena = fixture(count)?;
    let root = arena.root();
    let vessels = arena.clusters(root).keys().copied().collect::<Vec<_>>();
    arena.reset_clusters(root);
    Ok(Relayout {
        count,
        graph: wire(&arena)?,
        retired: fully_retired(&arena, &vessels),
    })
}

fn fully_retired(arena: &GraphArena, vessels: &[usize]) -> bool {
    vessels.iter().all(|&vessel| {
        let status = &arena.node_state[vessel];
        status.graph.is_none()
            && arena.ordered_graph.nodes[vessel].parent.is_none()
            && !status.is_cluster_vessel
            && status.nears.is_empty()
    })
}

fn wire(arena: &GraphArena) -> Result<String, Error> {
    let bytes =
        GraphArena::marshal_source_graph(Some((arena, arena.root())), Some(Cancellation::None))
            .map_err(|_| Error::InvalidGraph)?;
    String::from_utf8(bytes).map_err(|_| Error::InvalidGraph)
}

fn fixture(count: usize) -> Result<GraphArena, Error> {
    let nodes: Vec<_> = (0..count * 3)
        .map(|index| {
            let size = if index % 3 == 0 { 20 } else { 10 };
            json!({"id":index+1,"fixed":false,"active":true,"ownsGraph":true,
                "table":false,"isContainer":false,"forceHierarchy":false,"nears":[],
                "width":size,"height":size})
        })
        .collect();
    let edges: Vec<_> = (0..count)
        .flat_map(|i| {
            [i * 3 + 2, i * 3 + 3]
                .map(|leaf| json!({"id":0,"from":i*3+1,"to":leaf,"arrows":["none","none"]}))
        })
        .collect();
    let input = serde_json::from_value(json!({
        "nodes":nodes,"edges":edges,"containers":[[null,(1..=nodes.len()).collect::<Vec<_>>()]],
        "sequences":[],"rootHierarchy":false,"extractOnly":false,
    }))
    .map_err(|_| Error::InvalidGraph)?;
    let mut arena = source_fixture(&input)?;
    // The raw Go constructors leave D2 IDs, shape names and arrowheads unset.
    for (node, state) in arena
        .ordered_graph
        .nodes
        .iter_mut()
        .zip(&mut arena.node_state)
    {
        node.absolute_id.clear();
        state.source_shape_is_unset = true;
    }
    for (slot, edge) in arena.ordered_graph.edges.iter_mut().enumerate() {
        edge.absolute_id.clear();
        arena
            .edge_arrowheads
            .insert(slot, [String::new(), String::new()]);
    }

    let view = arena.root();
    let mut random = GoRand::new(1);
    let mut work = WorkGuard::new(Cancellation::None, "AddClustersTransactions", 1_000_000_000)
        .map_err(WorkError::into_layout_error)?;
    add_clusters(
        &mut arena,
        view,
        1,
        &mut random,
        Cancellation::None,
        &mut work,
    )?;
    if arena.clusters(view).len() != count {
        return Err(Error::InvalidGraph);
    }
    arena.cleanup_source_groups(view)?;
    arena
        .validate_source_view(view, Cancellation::None, "ResetClustersFixture")
        .map_err(|error| error.into_layout_error())?;
    Ok(arena)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_graph::source_views::{Endpoint, ViewId};

    fn legacy_reset(arena: &mut GraphArena, view: ViewId) {
        let prior = arena.clusters(view).clone();
        for (vessel, id) in prior {
            for abduction in arena.cluster_records[id.0].abductions.clone() {
                if let Some(node) = abduction.original_from {
                    arena.reconnect_edge(abduction.edge, node, Endpoint::From);
                }
                if let Some(node) = abduction.original_to {
                    arena.reconnect_edge(abduction.edge, node, Endpoint::To);
                }
            }
            for &node in &arena.cluster_records[id.0].nodes {
                let status = &mut arena.node_state[node];
                if status.cluster == Some(id) {
                    status.cluster = None;
                }
                status.nears.remove(&vessel);
            }
            for near in std::mem::take(&mut arena.node_state[vessel].nears) {
                arena.node_state[near].nears.remove(&vessel);
            }
            arena.view_mut(view).nodes.retain(|&node| node != vessel);
            for children in arena.containers_mut(view).values_mut() {
                children.retain(|&node| node != vessel);
            }
            arena.ordered_graph.nodes[vessel].parent = None;
            let status = &mut arena.node_state[vessel];
            status.graph = None;
            status.is_cluster_vessel = false;
        }
        arena.clusters_mut(view).clear();
    }

    #[test]
    fn reset_clusters_matches_legacy_relayout_state() {
        for count in COUNTS {
            let actual = run(count).unwrap();
            let mut legacy = fixture(count).unwrap();
            let view = legacy.root();
            legacy_reset(&mut legacy, view);
            assert!(actual.retired, "retire all {count} vessels");
            assert_eq!(actual.graph, wire(&legacy).unwrap(), "{count} clusters");
        }
    }
}
