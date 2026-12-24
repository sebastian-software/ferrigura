// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/discovery_correctness_test.go.

use serde::Serialize;
use serde_json::json;

use super::{
    Discovery, candidates,
    discovery::{dag, edge_directions},
};
use crate::Error;
use crate::go_rand::GoRand;
use crate::layout_graph::{
    LayoutGraph,
    source_sequences::add_sequences,
    source_trees::{preprocess_trees, source_fixture},
    source_views::{GraphArena, HierarchyId, HierarchyView},
};
use crate::limits::Cancellation;
use crate::source_engine::source_preprocess_view;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Checkpoints {
    members: [Vec<Member>; 2],
    retained_container_ids: Vec<i64>,
    replaced_container_ids: Vec<i64>,
    source_arrow: SourceArrow,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Member {
    id: i64,
    container: bool,
    ranks: Option<Vec<(i64, usize)>>,
}

#[derive(Debug, PartialEq, Serialize)]
struct SourceArrow {
    counts: [usize; 2],
    edges: Vec<[i64; 2]>,
}

/// Captures two actual hierarchy assignments and a source-arrow DAG.
/// # Errors
/// Returns an error if source preprocessing or hierarchy assignment fails.
pub fn source_hierarchy_recompute_checkpoints() -> Result<impl Serialize, Error> {
    run()
}

fn run() -> Result<Checkpoints, Error> {
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
    });
    // Pinned Go internal/testdata/layout/simple_container_hierarchy/graph.input.json.
    GraphArena::unmarshal_source_graph(
        include_bytes!("testdata/simple-container-input.json"),
        Some(&mut arena),
        Some(Cancellation::None),
    )
    .map_err(|_| Error::InvalidGraph)?;
    let view = arena.root();
    let mut random = GoRand::new(1);
    add_sequences(&mut arena, view, &mut random, Cancellation::None)?;
    source_preprocess_view(&mut arena, view)?;
    preprocess_trees(&mut arena, view, Cancellation::None)?;
    let mut discovery = Discovery::default();
    let mut assign = |arena: &mut GraphArena| {
        let eligible = candidates(arena, view);
        discovery.assign(arena, view, None, &eligible, Cancellation::None)
    };
    assign(&mut arena)?;
    let first = members(&arena);
    let containers: Vec<(usize, HierarchyId)> = arena
        .view(view)
        .nodes
        .iter()
        .filter(|&&node| arena.node_state[node].is_container)
        .filter_map(|&node| {
            arena.node_state[node]
                .hierarchy
                .map(|hierarchy| (node, hierarchy))
        })
        .collect();
    assign(&mut arena)?;
    let second = members(&arena);
    let mut retained_container_ids = Vec::new();
    let mut replaced_container_ids = Vec::new();
    for (slot, previous) in containers {
        if let Some(hierarchy) = arena.node_state[slot].hierarchy {
            let id = arena.ordered_graph.nodes[slot].id;
            retained_container_ids.push(id);
            if hierarchy != previous {
                replaced_container_ids.push(id);
            }
        }
    }
    Ok(Checkpoints {
        members: [first, second],
        retained_container_ids,
        replaced_container_ids,
        source_arrow: source_arrow()?,
    })
}

fn members(arena: &GraphArena) -> Vec<Member> {
    arena
        .view(arena.root())
        .nodes
        .iter()
        .map(|&node| {
            let state = &arena.node_state[node];
            let ranks = state.hierarchy.map(|hierarchy| {
                let mut levels: Vec<_> = arena.hierarchy_records[hierarchy.0]
                    .levels
                    .iter()
                    .map(|(&slot, &level)| (arena.ordered_graph.nodes[slot].id, level))
                    .collect();
                levels.sort_unstable();
                levels
            });
            Member {
                id: arena.ordered_graph.nodes[node].id,
                container: state.is_container,
                ranks,
            }
        })
        .collect()
}

fn source_arrow() -> Result<SourceArrow, Error> {
    let nodes = [1, 2].map(|id| {
        json!({
             "id":id,"fixed":false,"active":true,"ownsGraph":true,"table":false,"isContainer":false,
             "forceHierarchy":false,"nears":[],"width":10,"height":10,
        })
    });
    let input = serde_json::from_value(json!({
        "nodes":nodes,"edges":[{"id":0,"from":1,"to":2,"arrows":["triangle","none"]}],
        "containers":[[null,[1,2]]],"sequences":[],"rootHierarchy":false,"extractOnly":false,
    }))
    .map_err(|_| Error::InvalidGraph)?;
    let arena = source_fixture(&input)?;
    let view = arena.root();
    let levels = HierarchyView {
        levels: [(0, 1), (1, 0)].into_iter().collect(),
        ..HierarchyView::default()
    };
    let (forward, other) = edge_directions(&arena, view, &levels);
    let dag = dag::prepare(&arena, view, &mut dag::DagWork::new(Cancellation::None))
        .map_err(|_| Error::InvalidGraph)?;
    let ids: Vec<_> = dag.source_nodes().map(|node| node.id).collect();
    let edges = dag
        .edges
        .iter()
        .map(|edge| edge.owners.map(|slot| ids[slot]))
        .collect();
    Ok(SourceArrow {
        counts: [forward, other],
        edges,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assign_node_hierarchy_recomputes_container_membership() {
        let capture = run().unwrap();
        assert!(!capture.retained_container_ids.is_empty());
        assert_eq!(
            capture.replaced_container_ids,
            capture.retained_container_ids
        );
        assert_eq!(capture.members[0], capture.members[1]);
    }

    #[test]
    fn hierarchy_respects_source_arrow_direction() {
        assert_eq!(
            source_arrow().unwrap(),
            SourceArrow {
                counts: [1, 0],
                edges: vec![[2, 1]],
            }
        );
    }
}
