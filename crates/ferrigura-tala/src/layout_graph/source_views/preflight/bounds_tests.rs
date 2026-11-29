// SPDX-License-Identifier: MPL-2.0
// Source cases: D2 b463ea5, internal/layoutgraph/atomicity_p1_test.go.

use super::{Cancellation, GraphArena, MAX_NODES, MAX_POSITIONED_ROUTE_POINTS, MAX_TOPOLOGY_DEPTH};
use super::{PreflightError, REFERENCE_LIMIT};
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, NodeState, SequenceId, SequenceView, TreeId, TreeView, tests::arena,
};

fn validate(graph: &GraphArena, name: &str, expected: Result<(), PreflightError>) {
    let got = graph.validate_source_view(graph.root(), Cancellation::None, "test");
    assert_eq!(got, expected, "{name}");
    let reason = match got {
        Ok(()) => "accepted".into(),
        Err(PreflightError::NodeLimit) => "unique node count".into(),
        Err(PreflightError::ReferenceLimit) => "topology references".into(),
        Err(PreflightError::RoutePointLimit) => "route point count".into(),
        Err(PreflightError::Cycle(relation)) => format!("{relation} cycle"),
        Err(PreflightError::Depth(relation)) => format!("{relation} depth"),
        Err(error) => panic!("{name}: {error:?}"),
    };
    println!(
        "TALA_SOURCE_PREFLIGHT_BOUND {}",
        serde_json::json!([name, reason])
    );
}

fn forest_node(node: usize, children: Vec<TreeId>) -> TreeView {
    TreeView {
        node,
        parent: None,
        children: children.into(),
        sentinel_edge: None,
        orientation: None,
    }
}

#[test]
fn source_preflight_counts_hidden_nodes_and_accepts_the_nil_forest_owner() {
    let mut hidden = arena(1, &[]);
    let root = hidden.root();
    hidden.view_mut(root).nodes.clear();
    hidden.ordered_graph.nodes[0].width = 1.0;
    hidden.ordered_graph.nodes[0].height = 1.0;
    hidden.node_state[0] = NodeState::default();
    for slot in 1..=MAX_NODES {
        let mut node = hidden.ordered_graph.nodes[0].clone();
        node.id = i64::try_from(slot + 1).unwrap();
        node.input_index = slot;
        hidden.ordered_graph.nodes.push(node);
        hidden.node_state.push(NodeState::default());
    }
    hidden
        .containers_mut(root)
        .insert(None, (0..=MAX_NODES).collect());
    validate(
        &hidden,
        "hidden distinct nodes",
        Err(PreflightError::NodeLimit),
    );

    let mut forest = arena(1, &[]);
    let root = forest.root();
    forest.view_mut(root).nodes.clear();
    forest.containers_mut(root).clear();
    forest.node_state[0] = NodeState::default();
    forest.tree_records.push(forest_node(0, Vec::new()));
    forest.trees_mut(root).insert(None, vec![TreeId(0)].into());
    validate(&forest, "nil forest owner", Ok(()));
}

#[test]
fn source_preflight_bounds_runtime_capacity_and_ownership() {
    let mut graph = arena(1, &[]);
    let root = graph.root();
    graph.containers_mut(root).clear();
    let mut active = Vec::with_capacity(REFERENCE_LIMIT + 2);
    active.push(0);
    graph.view_mut(root).nodes = active;
    validate(
        &graph,
        "aggregate slice capacity",
        Err(PreflightError::ReferenceLimit),
    );

    let mut graph = arena(2, &[[0, 1]]);
    let root = graph.root();
    graph.containers_mut(root).clear();
    graph
        .edge_routes
        .insert(0, Vec::with_capacity(MAX_POSITIONED_ROUTE_POINTS + 1));
    validate(
        &graph,
        "route slice capacity",
        Err(PreflightError::RoutePointLimit),
    );

    let mut graph = arena(2, &[]);
    let root = graph.root();
    let containers = graph.containers_mut(root);
    containers.clear();
    containers.insert(Some(0), vec![1]);
    containers.insert(Some(1), vec![0]);
    graph.node_state[0].is_container = true;
    graph.node_state[1].is_container = true;
    validate(
        &graph,
        "descendant cycle",
        Err(PreflightError::Cycle("descendant")),
    );

    let count = MAX_TOPOLOGY_DEPTH + 1;
    let mut graph = arena(count, &[]);
    let root = graph.root();
    graph.containers_mut(root).clear();
    for node in 0..count {
        let parent = node.checked_sub(1);
        graph.node_state[node].is_container = true;
        graph.ordered_graph.nodes[node].parent = parent;
        graph.containers_mut(root).insert(parent, vec![node]);
    }
    validate(
        &graph,
        "container depth",
        Err(PreflightError::Depth("container parent")),
    );

    let mut graph = arena(2, &[]);
    let root = graph.root();
    graph.view_mut(root).nodes.clear();
    graph.containers_mut(root).clear();
    for node in &mut graph.node_state {
        node.graph = None;
    }
    graph.tree_records.push(forest_node(0, vec![TreeId(1)]));
    graph.tree_records.push(forest_node(1, vec![TreeId(0)]));
    graph.trees_mut(root).insert(None, vec![TreeId(0)].into());
    validate(
        &graph,
        "tree child cycle",
        Err(PreflightError::Cycle("tree child")),
    );

    let mut graph = cluster_chain(2);
    graph.ordered_graph.nodes[3].parent = Some(0);
    validate(
        &graph,
        "effective container cycle",
        Err(PreflightError::Cycle("effective container parent")),
    );
    let mut graph = cluster_chain(count);
    let root = graph.root();
    graph.view_mut(root).nodes = (0..count)
        .flat_map(|index| [index, count + index])
        .collect();
    validate(
        &graph,
        "effective container depth",
        Err(PreflightError::Depth("effective container parent")),
    );

    for (group, name) in [(Group::Cluster, "cluster"), (Group::Sequence, "sequence")] {
        let mut graph = arena(2, &[]);
        graph.containers_mut(graph.root()).clear();
        add_group(&mut graph, group, 0, 1, Vec::new());
        add_group(&mut graph, group, 1, 0, Vec::new());
        validate(
            &graph,
            &format!("{name} ancestry cycle"),
            Err(PreflightError::Cycle("ancestry parent")),
        );
        let mut graph = arena(count, &[]);
        graph.containers_mut(graph.root()).clear();
        for node in 0..count - 1 {
            add_group(&mut graph, group, node, node + 1, Vec::new());
        }
        validate(
            &graph,
            &format!("{name} ancestry depth"),
            Err(PreflightError::Depth("ancestry parent")),
        );
    }
}

#[derive(Clone, Copy)]
enum Group {
    Cluster,
    Sequence,
}

fn add_group(
    graph: &mut GraphArena,
    group: Group,
    member: usize,
    vessel: usize,
    nodes: Vec<usize>,
) {
    let root = graph.root();
    match group {
        Group::Cluster => {
            let id = ClusterId(graph.cluster_records.len());
            graph.cluster_records.push(ClusterView {
                owner: Some(root),
                vessel: Some(vessel),
                nodes: nodes.into(),
                ..ClusterView::default()
            });
            graph.clusters_mut(root).insert(vessel, id);
            graph.node_state[member].cluster = Some(id);
        }
        Group::Sequence => {
            let id = SequenceId(graph.sequence_records.len());
            graph.sequence_records.push(SequenceView {
                owner: Some(root),
                vessel: Some(vessel),
                nodes: nodes.into(),
                ..SequenceView::default()
            });
            graph.sequences_mut(root).insert(vessel, id);
            graph.node_state[member].sequence = Some(id);
        }
    }
}

fn cluster_chain(count: usize) -> GraphArena {
    let mut graph = arena(2 * count, &[]);
    graph.containers_mut(graph.root()).clear();
    for member in 0..count {
        let vessel = count + member;
        graph.node_state[vessel].is_cluster_vessel = true;
        graph.ordered_graph.nodes[vessel].id = 10_000 + i64::try_from(member).unwrap();
        graph.ordered_graph.nodes[vessel].parent = (member + 1 < count).then_some(member + 1);
        add_group(&mut graph, Group::Cluster, member, vessel, vec![member]);
    }
    graph
}

fn reserving_container_graph(reverse: bool) -> GraphArena {
    let mut graph = arena(33, &[]);
    let root = graph.root();
    graph.containers_mut(root).clear();
    graph.containers_mut(root).insert(None, vec![0, 2]);
    graph.node_state[0].is_container = true;
    graph.node_state[2].is_container = true;
    let mut reserved = Vec::with_capacity(REFERENCE_LIMIT - 40);
    reserved.push(1);
    let mut children = [(0, reserved), (2, (3..33).collect())];
    if reverse {
        children.reverse();
    }
    for (container, children) in children {
        for &child in &children {
            graph.ordered_graph.nodes[child].parent = Some(container);
        }
        graph.containers_mut(root).insert(Some(container), children);
    }
    graph
}

#[test]
fn source_topology_reference_limit_reports_the_operation_without_the_reference() {
    for run in 0..20 {
        let graph = reserving_container_graph(run % 2 != 0);
        let error = graph
            .validate_source_view(graph.root(), Cancellation::None, "test")
            .unwrap_err();
        assert_eq!(error, PreflightError::ReferenceLimit);
        assert_eq!(
            error.to_string(),
            "TALA engine topology references exceed limit 1000000",
            "run {run}"
        );
        println!("FERRIGURA_TOPOLOGY_LIMIT {run} {error}");
    }

    let mut graph = arena(2, &[[0, 1]]);
    let mut reserved = Vec::with_capacity(REFERENCE_LIMIT + 1);
    reserved.push(0);
    graph.ordered_graph.nodes[0].incident_edges = reserved;
    let error = graph
        .validate_combination_views(graph.root(), &[], Cancellation::None, "CombineSubgraphs")
        .unwrap_err();
    assert_eq!(error, PreflightError::CombineReferenceLimit);
    assert_eq!(error.into_layout_error(), crate::Error::WorkLimit);
    assert_eq!(
        error.to_string(),
        "TALA CombineSubgraphs topology references exceed limit 1000000"
    );
    println!("FERRIGURA_TOPOLOGY_LIMIT combine {error}");
}
