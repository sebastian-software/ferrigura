use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::Graph;
use crate::layout_graph::{pilot::cluster_cleanup_checkpoint, pilot::cluster_workspace_checkpoint};

fn publishing() -> Graph {
    let stages: Vec<Value> =
        serde_json::from_str(include_str!("../tree_preprocess/fixtures.json")).unwrap();
    serde_json::from_value(
        stages
            .into_iter()
            .find(|stage| stage["name"] == "publishing-flow")
            .unwrap()["input"]
            .clone(),
    )
    .unwrap()
}

#[test]
fn collapsed_publishing_workspaces_match_all_three_pinned_go_seeds() {
    #[derive(Deserialize)]
    struct Case {
        seed: i64,
        workspace: Capture,
    }
    let graph = publishing();
    let cases: Vec<Case> = serde_json::from_str(include_str!("publishing.json")).unwrap();
    assert_eq!(
        cases.iter().map(|case| case.seed).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    for Case { seed, workspace } in cases {
        let actual = cluster_workspace_checkpoint(&graph, seed).unwrap();
        assert_eq!(actual, workspace, "seed {seed}");
    }
}

#[test]
fn cleanup_publishing_workspace_matches_pinned_go_after_packing() {
    #[derive(Deserialize)]
    struct Case {
        seed: i64,
        placed: Capture,
        expanded: Capture,
    }
    let Case {
        seed,
        placed,
        expanded,
    } = serde_json::from_str(include_str!("publishing-cleanup.json")).unwrap();
    let actual = cluster_cleanup_checkpoint(&publishing(), seed, placed).unwrap();
    assert_eq!(actual, expanded);
}

#[test]
fn preserves_external_random_consumption() {
    let graph = cluster_id_fixture();
    let trees = TreePreprocess::from_authored(&graph);
    let mut stream = GoRand::new(19);
    let workspace = ClusterWorkspace::collapse(&graph, &trees, &[], 1, &mut stream).unwrap();

    let mut reference = GoRand::new(19);
    let vessel_id = i64::try_from(reference.int63()).unwrap();
    assert_eq!(workspace.clusters.len(), 1);
    assert_eq!(workspace.clusters[0].vessel.id, vessel_id);
    assert_eq!(stream.int63(), reference.int63());
}

#[test]
fn cluster_vessels_follow_reverse_depth_first_container_order() {
    // Go installs these vessels directly and visits each scope's children in
    // their stored order, including the deliberately unsorted last scope.
    use Endpoint::{Node, Vessel};
    let containers = vec![
        vec![Node(0), Vessel(0)],
        vec![Node(1), Vessel(1)],
        vec![Node(2), Vessel(2)],
        vec![Node(3), Vessel(3)],
        vec![Vessel(4), Vessel(6), Vessel(5)],
    ];
    let workspace = ClusterWorkspace {
        nodes: (0..7).map(Vessel).chain((0..4).map(Node)).collect(),
        edges: Vec::new(),
        containers,
        endpoints: Vec::new(),
        authored: (0usize..4)
            .map(|index| WorkspaceNode {
                id: i64::try_from(index).unwrap() + 1,
                parent: index.checked_sub(1),
                position: None,
                width: 100.0,
                height: 100.0,
                incident: Vec::new(),
            })
            .collect(),
        clusters: (0usize..7)
            .map(|index| {
                let slot = if index < 4 { index } else { 4 };
                let container = slot.checked_sub(1);
                InstalledCluster {
                    vessel: WorkspaceNode {
                        id: i64::try_from(index).unwrap() + 5,
                        parent: container,
                        position: None,
                        width: 100.0,
                        height: 100.0,
                        incident: Vec::new(),
                    },
                    container,
                    members: Vec::new(),
                    arrangement: Arrangement::Row,
                    desired_arrangement: Arrangement::Row,
                    padding: 0.0,
                    fixed_size: false,
                    abductions: Vec::new(),
                }
            })
            .collect(),
    };
    let order: Vec<_> = workspace
        .cluster_rdfs_order()
        .into_iter()
        .map(|cluster| workspace.clusters[cluster].vessel.id)
        .collect();
    assert_eq!(order, [9, 11, 10, 8, 7, 6, 5]);
}

#[test]
fn add_clusters_avoids_ordinary_node_id_collision() {
    let mut graph = cluster_id_fixture();
    let mut stream = GoRand::new(19);
    let drawn = i64::try_from(stream.int63()).unwrap();
    let next = stream.int63();
    graph.nodes[0].id = drawn;
    let trees = TreePreprocess::from_authored(&graph);
    let mut stream = GoRand::new(19);
    let result = ClusterWorkspace::collapse(&graph, &trees, &[], 1, &mut stream).unwrap();
    assert_eq!(result.clusters.len(), 1);
    assert_eq!(result.clusters[0].vessel.id, drawn + 1);
    assert_eq!(stream.int63(), next);
    assert_eq!(result.node(Endpoint::Node(0)).id, drawn);
}

fn cluster_id_fixture() -> LayoutGraph {
    let nodes = ["a", "b", "c"].map(|id| json!({ "id": id, "shape": "rect", "isGroup": false, "width": 5, "height": 5, "label": "", "labelWidth": 0, "labelHeight": 0 }));
    let edges = ["b", "c"].map(|target| json!({ "id": target, "source": "a", "target": target, "sourceArrow": false, "targetArrow": false, "label": "", "labelWidth": 0, "labelHeight": 0 }));
    let graph: Graph = serde_json::from_value(json!({ "nodes": nodes, "edges": edges })).unwrap();
    let mut graph = LayoutGraph::translate(&graph).unwrap();
    for (id, node) in (1..).zip(&mut graph.nodes) {
        node.id = id;
    }
    graph
}

#[test]
fn vessel_id_walk_wraps_and_reserves_each_collision_slot() {
    let mut reserved = HashSet::from([i64::MAX, 0]);
    assert_eq!(reserve_id(&mut reserved, i64::MAX.unsigned_abs()), 1);
    assert_eq!(reserve_id(&mut reserved, i64::MAX.unsigned_abs()), 2);
}
