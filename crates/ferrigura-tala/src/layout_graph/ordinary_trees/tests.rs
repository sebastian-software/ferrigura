use serde::Deserialize;
use serde_json::{Value, json};

use super::proof::{CoreCapture, PlacedCapture, checkpoint};
use super::*;
use crate::{Graph, go_rand::GoRand};

#[test]
fn publishing_go_portable_core_preserves_both_attachment_orders() {
    #[derive(Deserialize)]
    struct Case {
        seed: i64,
        core: CoreCapture,
        expected: PlacedCapture,
    }
    let graphs: Vec<Value> =
        serde_json::from_str(include_str!("../tree_preprocess/fixtures.json")).unwrap();
    let measured: Graph = serde_json::from_value(
        graphs
            .into_iter()
            .find(|entry| entry["name"] == "publishing-flow")
            .unwrap()["input"]
            .clone(),
    )
    .unwrap();
    let Case {
        seed,
        core,
        expected,
    } = serde_json::from_str(include_str!("publishing.json")).unwrap();
    assert_eq!(checkpoint(&measured, seed, core).unwrap(), expected);
}

#[test]
fn placement_trees_do_not_merge_disconnected_sentinels() {
    let graph = graph_with_ids(
        &[101, 102, 103, 104, 201, 202, 203, 204],
        &[
            (0, 1, true),
            (0, 2, true),
            (0, 3, true),
            (4, 5, false),
            (4, 6, false),
            (4, 7, false),
        ],
    );
    let (detached, component) = workspace(&graph);
    assert_eq!(
        detached
            .tree_roots
            .iter()
            .filter(|roots| !roots.is_empty())
            .count(),
        2
    );
    let tiles = make_tiles(&graph, &detached, &component, &mut Work(MAX_WORK)).unwrap();
    assert_eq!(tiles.len(), 2);
    for tile in tiles {
        let sentinel = tile.nodes[0].node;
        for &child in &tile.nodes[0].children {
            let edge = &graph.edges[tile.nodes[child].edge.unwrap()];
            assert!(edge.from == sentinel || edge.to == sentinel);
        }
    }
}

#[test]
fn build_placement_trees_for_isolated_tree() {
    let graph = graph_with_ids(
        &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13],
        &[
            (0, 1, true),
            (2, 1, true),
            (3, 1, true),
            (4, 0, true),
            (4, 5, true),
            (4, 6, true),
            (0, 8, true),
            (8, 9, true),
            (8, 10, true),
            (0, 7, false),
            (7, 11, true),
            (7, 12, true),
        ],
    );
    let (detached, component) = workspace(&graph);
    let tiles = make_tiles(&graph, &detached, &component, &mut Work(MAX_WORK)).unwrap();
    assert_eq!(tiles.len(), 3);
    let mut groups: Vec<_> = tiles.iter().map(roots).collect();
    for group in &mut groups {
        group.sort_unstable();
    }
    groups.sort_unstable();
    assert_eq!(groups, [vec![1], vec![4], vec![7, 8]]);
}

#[test]
fn placement_trees_in_direction_order() {
    for _ in 0..40 {
        let graph = graph_with_ids(
            &[0, 1, 2, 3, 4, 5, 6],
            &[
                (1, 0, true),
                (2, 0, true),
                (3, 0, true),
                (0, 4, true),
                (0, 5, true),
                (0, 6, true),
            ],
        );
        let (detached, component) = workspace(&graph);
        let tiles = make_tiles(&graph, &detached, &component, &mut Work(MAX_WORK)).unwrap();
        assert_eq!(
            tiles.iter().map(roots).collect::<Vec<_>>(),
            [vec![1, 2, 3], vec![4, 5, 6]]
        );
    }
}

fn roots(tile: &Tile) -> Vec<usize> {
    tile.nodes[0]
        .children
        .iter()
        .map(|&slot| tile.nodes[slot].node)
        .collect()
}

fn workspace(graph: &LayoutGraph) -> (TreePreprocess, ClusterWorkspace) {
    let detached = graph.tree_preprocess().unwrap();
    let component =
        ClusterWorkspace::collapse(graph, &detached, &[], 1, &mut GoRand::new(1)).unwrap();
    (detached, component)
}

fn graph_with_ids(ids: &[i64], edges: &[(usize, usize, bool)]) -> LayoutGraph {
    let nodes: Vec<_> = (0..ids.len())
        .map(|index| {
            json!({
                "id": format!("n{index}"), "shape": "rect", "isGroup": false,
                "width": 10, "height": 10, "label": "", "labelWidth": 0, "labelHeight": 0
            })
        })
        .collect();
    let edges: Vec<_> = edges.iter().enumerate().map(|(index, &(source, target, directed))| json!({
        "id": format!("e{index}"), "source": format!("n{source}"), "target": format!("n{target}"),
        "sourceArrow": false, "targetArrow": directed, "label": "", "labelWidth": 0, "labelHeight": 0
    })).collect();
    let graph: Graph = serde_json::from_value(json!({ "nodes": nodes, "edges": edges })).unwrap();
    let mut graph = LayoutGraph::translate(&graph).unwrap();
    for (node, id) in graph.nodes.iter_mut().zip(ids) {
        node.id = *id;
    }
    graph
}
