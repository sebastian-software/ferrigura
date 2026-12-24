// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/clone_parity_test.go.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::fast_hash::FastHashMap;
use crate::layout_graph::source_views::{
    EdgeLabelState, HerdId, LongDistanceNeighborRequirements, SourceEdgeStyle, SourceStyleScalar,
    herds::HerdAssignment,
};
use crate::layout_graph::{Arrangement, Direction, Label};
use crate::route_output::Anchor;

const CONTEXT: Option<Cancellation<'static>> = Some(Cancellation::None);

fn point([x, y]: [f64; 2]) -> Point {
    Point { x, y }
}

fn raw_graph(nodes: &[i64], edges: &[[usize; 2]], active: &[usize]) -> GraphArena {
    let mut graph = arena(nodes.len(), edges);
    let root = graph.root();
    graph.containers_mut(root).clear();
    graph.view_mut(root).nodes = active.to_vec();
    for (slot, &id) in nodes.iter().enumerate() {
        let body = &mut graph.ordered_graph.nodes[slot];
        body.id = id;
        body.absolute_id.clear();
        body.incident_edges.clear();
        let state = &mut graph.node_state[slot];
        state.top_left = None;
        state.graph = active.contains(&slot).then_some(root);
        state.source_shape_is_unset = true;
    }
    for (slot, (&[from, to], edge)) in edges.iter().zip(&mut graph.ordered_graph.edges).enumerate()
    {
        edge.id = 0;
        edge.absolute_id.clear();
        edge.from = from;
        edge.to = to;
        edge.target_arrow = false;
        edge.source_arrow = false;
        edge.min_width = 0.0;
        edge.min_height = 0.0;
        graph
            .edge_arrowheads
            .insert(slot, [String::new(), String::new()]);
        graph.ordered_graph.nodes[from].incident_edges.push(slot);
        graph.ordered_graph.nodes[to].incident_edges.push(slot);
    }
    graph
}

fn body(graph: &mut GraphArena, slot: usize, size: [f64; 2], at: [f64; 2]) {
    let record = &mut graph.ordered_graph.nodes[slot];
    [record.width, record.height] = size;
    graph.node_state[slot].top_left = Some(point(at));
}

fn cluster(graph: &mut GraphArena, vessel: usize, nodes: &[usize], parent: Option<usize>) {
    let root = graph.root();
    let id = ClusterId(graph.cluster_records.len());
    graph.cluster_records.push(ClusterView {
        owner: Some(root),
        vessel: Some(vessel),
        nodes: nodes.to_vec().into(),
        container: parent,
        ..Default::default()
    });
    graph.clusters_mut(root).insert(vessel, id);
    for &node in nodes {
        graph.node_state[node].cluster = Some(id);
    }
}

fn sequence(graph: &mut GraphArena, vessel: usize, nodes: &[usize], parent: Option<usize>) {
    let root = graph.root();
    let id = SequenceId(graph.sequence_records.len());
    graph.sequence_records.push(SequenceView {
        owner: Some(root),
        vessel: Some(vessel),
        nodes: nodes.to_vec().into(),
        container: parent,
        ..Default::default()
    });
    graph.sequences_mut(root).insert(vessel, id);
    for &node in nodes {
        graph.node_state[node].sequence = Some(id);
    }
}

fn tree(graph: &mut GraphArena, sentinel: usize, node: usize, edge: usize) {
    let id = TreeId(graph.tree_records.len());
    graph.tree_records.push(TreeView {
        node,
        parent: None,
        children: Default::default(),
        sentinel_edge: Some(edge),
        orientation: None,
    });
    graph
        .trees_mut(graph.root())
        .entry(Some(sentinel))
        .or_default()
        .push(id);
}

fn hub(graph: &mut GraphArena, owner: usize, spokes: Vec<usize>) {
    let table = graph.view(graph.root()).entities.hubs;
    graph
        .tables
        .hubs
        .get_mut(table)
        .insert(owner, spokes.into());
}

fn abduction(edge: usize, first: usize, peer: usize, vessel: usize) -> SourceEdgeAbduction {
    SourceEdgeAbduction {
        identity: SourceEdgeAbduction::new_identity(),
        edge,
        original_from: Some(first),
        original_to: Some(peer),
        current_from: Some(vessel),
        current_to: Some(peer),
    }
}

fn layout_state() -> GraphArena {
    let mut graph = raw_graph(
        &[1, 6, 9, 10, 7, 2, 3, 4, 5],
        &[[5, 1], [7, 1], [1, 4]],
        &[0, 1, 2, 3, 4],
    );
    let root = graph.root();
    graph.view_mut(root).cell_size = 40.0;
    graph.view_mut(root).is_root_hierarchy = true;
    for (slot, (size, at)) in [
        ([300.0, 200.0], [0.0, 0.0]),
        ([40.0, 30.0], [400.0, 100.0]),
        ([100.0, 40.0], [50.0, 50.0]),
        ([100.0, 40.0], [50.0, 120.0]),
        ([30.0, 30.0], [460.0, 100.0]),
        ([40.0, 40.0], [50.0, 50.0]),
        ([40.0, 40.0], [110.0, 50.0]),
        ([40.0, 40.0], [50.0, 120.0]),
        ([40.0, 40.0], [90.0, 120.0]),
    ]
    .into_iter()
    .enumerate()
    {
        body(&mut graph, slot, size, at);
        graph.node_state[slot].graph = Some(root);
    }
    let label = |text: &str, width, height| Label {
        text: text.into(),
        width,
        height,
    };
    graph.ordered_graph.nodes[0].label = Some(label("container", 80.0, 20.0));
    graph.set_decoration_positions(0, Some(14), Some(13));
    let decoration = &mut graph.ordered_graph.nodes[0].packing_decoration;
    decoration.label_position_fixed = true;
    decoration.icon_position_fixed = true;
    graph.herd_records.push(HerdAssignment::default());
    graph.node_state[0].herd = Some(HerdId(0));
    graph.node_state[0].loop_offsets = Some([0.0, 10.0, 0.0, 0.0]);
    graph.node_state[0].long_distance_neighbors.insert(
        1,
        LongDistanceNeighborRequirements {
            edge_count: 1,
            max_width: 10,
            max_height: 20,
        },
    );

    graph.containers_mut(root).insert(None, vec![0, 1, 4]);
    graph.containers_mut(root).insert(Some(0), vec![2, 3]);
    graph.node_state[0].is_container = true;
    graph.ordered_graph.nodes[0].children = vec![2, 3];
    for slot in [2, 3] {
        graph.ordered_graph.nodes[slot].parent = Some(0);
    }

    cluster(&mut graph, 2, &[5, 6], Some(0));
    let group = &mut graph.cluster_records[0];
    group.arrangement = Some(Arrangement::Row);
    group.desired_arrangement = Some(Arrangement::Column);
    group.padding = 20.0;
    group.fixed_size = true;
    group.abductions.push(abduction(0, 5, 1, 2));
    sequence(&mut graph, 3, &[7, 8], Some(0));
    graph.sequence_records[0]
        .abductions
        .push(abduction(1, 7, 1, 3));

    for (edge, points) in [
        [[90.0, 70.0], [400.0, 115.0]],
        [[90.0, 140.0], [400.0, 115.0]],
        [[440.0, 115.0], [460.0, 115.0]],
    ]
    .into_iter()
    .enumerate()
    {
        graph.edge_routes.insert(edge, points.map(point).to_vec());
    }
    graph.set_source_edge_style(
        0,
        SourceEdgeStyle {
            stroke: Some(SourceStyleScalar {
                value: "blue".into(),
            }),
            ..Default::default()
        },
    );
    graph.ordered_graph.edges[0].label = Some(label("cluster edge", 70.0, 18.0));
    graph.ordered_graph.edges[0].is_curve = true;
    graph.edge_labels.insert(
        0,
        EdgeLabelState {
            anchor: Some(Anchor::UnlockedMiddle),
            fixed: true,
            ..Default::default()
        },
    );

    tree(&mut graph, 1, 4, 2);
    graph.tree_records[0].orientation = Some(Direction::Right);
    graph.node_state[5].nears.insert(7);
    graph.node_state[7].nears.insert(5);
    graph.hierarchy_records.push(HierarchyView {
        levels: FastHashMap::from_iter([(0, 0), (1, 1), (4, 2)]),
        level_count: 3,
    });
    for slot in [0, 1, 4] {
        graph.node_state[slot].hierarchy = Some(HierarchyId(0));
    }
    hub(&mut graph, 1, vec![2, 3]);
    let table = graph.view(root).entities.directions;
    graph
        .tables
        .directions
        .get_mut(table)
        .extend([(None, Direction::Bottom), (Some(0), Direction::Right)]);
    let derived = graph
        .tables
        .common_uncle_siblings
        .insert(FastHashMap::from_iter([(1, Arc::new(vec![4].into()))]));
    graph.view_mut(root).entities.common_uncle_siblings = Some(derived);
    graph
}

fn detached_tree() -> GraphArena {
    let mut graph = raw_graph(&[1, 2], &[[0, 1]], &[0]);
    let root = graph.root();
    graph.view_mut(root).edges.clear();
    for record in &mut graph.ordered_graph.nodes {
        record.incident_edges.clear();
    }
    body(&mut graph, 0, [20.0, 20.0], [0.0, 0.0]);
    body(&mut graph, 1, [20.0, 20.0], [40.0, 0.0]);
    graph.node_state[1].graph = Some(root);
    graph
        .edge_routes
        .insert(0, vec![point([20.0, 10.0]), point([40.0, 10.0])]);
    tree(&mut graph, 0, 1, 0);
    graph
}

fn inactive_groups() -> GraphArena {
    let mut graph = raw_graph(&[1, 2, 3, 4, 5, 9, 10], &[[0, 4], [2, 4]], &[0, 1, 2, 3, 4]);
    for slot in 0..5 {
        body(&mut graph, slot, [20.0, 20.0], [(slot * 30) as f64, 0.0]);
    }
    for record in &mut graph.ordered_graph.nodes[5..] {
        [record.width, record.height] = [60.0, 20.0];
    }
    cluster(&mut graph, 5, &[0, 1], None);
    graph.cluster_records[0].arrangement = Some(Arrangement::Row);
    graph.cluster_records[0]
        .abductions
        .push(abduction(0, 0, 4, 5));
    sequence(&mut graph, 6, &[2, 3], None);
    graph.sequence_records[0]
        .abductions
        .push(abduction(1, 2, 4, 6));
    hub(&mut graph, 4, vec![5, 6]);
    graph
}

fn shared_inactive_vessel() -> GraphArena {
    let mut graph = raw_graph(&[1, 2, 3, 4, 9], &[], &[0, 1, 2, 3]);
    for record in &mut graph.ordered_graph.nodes[..4] {
        [record.width, record.height] = [20.0, 20.0];
    }
    graph.ordered_graph.nodes[4].width = 60.0;
    graph.ordered_graph.nodes[4].height = 20.0;
    cluster(&mut graph, 4, &[0, 1], None);
    sequence(&mut graph, 4, &[2, 3], None);
    graph
}

fn cloned(graph: &GraphArena) -> Result<GraphArena, CloneError> {
    graph.clone_source_view(graph.root(), CONTEXT)
}

fn wire(graph: &GraphArena) -> Vec<u8> {
    GraphArena::marshal_source_graph(Some((graph, graph.root())), CONTEXT).unwrap()
}

fn codec(bytes: &[u8]) -> Result<GraphArena, super::super::super::graph_json::GraphJsonError> {
    let mut target = raw_graph(&[], &[], &[]);
    GraphArena::unmarshal_source_graph(bytes, Some(&mut target), CONTEXT)?;
    Ok(target)
}

fn ids(graph: &GraphArena, slots: &[usize]) -> Vec<i64> {
    slots
        .iter()
        .map(|&slot| graph.ordered_graph.nodes[slot].id)
        .collect()
}

fn report(name: &str, receipt: Value) {
    println!(
        "TALA_CLONE_PARITY {}",
        json!({ "case": name, "observed": receipt })
    );
}

#[test]
fn source_clone_matches_graph_json_projection() {
    for (name, original) in [
        ("empty", raw_graph(&[], &[], &[])),
        ("layout state", layout_state()),
        ("detached tree records", detached_tree()),
        ("inactive grouping vessels", inactive_groups()),
        ("shared inactive grouping vessel", shared_inactive_vessel()),
    ] {
        let direct = cloned(&original).unwrap();
        let decoded = codec(&wire(&original)).unwrap();
        let direct = wire(&direct);
        assert_eq!(direct, wire(&decoded), "{name}");
        report(name, serde_json::from_slice(&direct).unwrap());
    }
}

#[test]
fn source_clone_keeps_inactive_grouping_vessels_detached() {
    let direct = cloned(&inactive_groups()).unwrap();
    let root = direct.root();
    let group = &direct.cluster_records[0];
    let sequence = &direct.sequence_records[0];
    assert_eq!(direct.cluster_records.len(), 1);
    assert_eq!(direct.sequence_records.len(), 1);
    assert_eq!(group.owner, Some(root));
    assert_eq!(sequence.owner, Some(root));
    let vessels = [group.vessel.unwrap(), sequence.vessel.unwrap()];
    assert!(
        vessels
            .iter()
            .all(|&node| direct.node_state[node].graph.is_none())
    );
    report("detached vessels", json!(ids(&direct, &vessels)));
}

#[test]
fn source_clone_accepts_exact_inactive_vessel_hub_spokes() {
    let original = inactive_groups();
    assert!(codec(&wire(&original)).is_ok());
    let direct = cloned(&original).unwrap();
    let expected = [
        direct.cluster_records[0].vessel.unwrap(),
        direct.sequence_records[0].vessel.unwrap(),
    ];
    let spokes = &direct.hubs(direct.root())[&4];
    assert_eq!(spokes, &expected);
    report("inactive spokes", json!(ids(&direct, spokes)));
}

#[test]
fn source_clone_owns_independent_projected_graph_state() {
    let mut original = layout_state();
    let mut direct = cloned(&original).unwrap();
    let root = direct.root();
    let first = original.view(original.root()).edges[0];
    let cloned_first = direct.view(root).edges[0];
    let original_edge = &original.ordered_graph.edges[first];
    let cloned_edge = &direct.ordered_graph.edges[cloned_first];
    assert!(!std::ptr::eq(original_edge, cloned_edge));
    for (original_node, cloned_node) in [
        (original_edge.from, cloned_edge.from),
        (original_edge.to, cloned_edge.to),
    ] {
        assert!(!std::ptr::eq(
            &original.ordered_graph.nodes[original_node],
            &direct.ordered_graph.nodes[cloned_node]
        ));
    }
    let original_point = &original.edge_routes[&first][0];
    let direct_point = &mut direct.edge_routes.get_mut(&cloned_first).unwrap()[0];
    assert!(!std::ptr::eq(original_point, direct_point));
    direct_point.x += 1.0;
    assert_ne!(original_point.x, direct_point.x);
    let original_x = original_point.x;
    let source_stroke = original
        .source_edge_style_mut(first)
        .stroke
        .as_ref()
        .unwrap();
    let stroke = direct
        .source_edge_style_mut(cloned_first)
        .stroke
        .as_mut()
        .unwrap();
    assert!(!std::ptr::eq(source_stroke, stroke));
    stroke.value = "changed".into();

    let original_wire: Value = serde_json::from_slice(&wire(&original)).unwrap();
    let direct_wire: Value = serde_json::from_slice(&wire(&direct)).unwrap();
    let original_stroke = &original_wire["edges"][0]["style"]["stroke"]["value"];
    let direct_stroke = &direct_wire["edges"][0]["style"]["stroke"]["value"];
    assert_eq!(original_stroke, "blue");
    assert_eq!(direct_stroke, "changed");

    let cluster = &direct.cluster_records[0];
    let sequence = &direct.sequence_records[0];
    assert_eq!(cluster.owner, Some(root));
    assert_eq!(sequence.owner, Some(root));
    for vessel in [cluster.vessel, sequence.vessel] {
        assert_eq!(direct.node_state[vessel.unwrap()].graph, Some(root));
    }
    assert_eq!(
        direct.node_state[cluster.nodes[0]].cluster,
        Some(ClusterId(0))
    );
    assert_eq!(
        direct.node_state[sequence.nodes[0]].sequence,
        Some(SequenceId(0))
    );
    assert_eq!(cluster.abductions[0].edge, direct.view(root).edges[0]);
    assert_eq!(sequence.abductions[0].edge, direct.view(root).edges[1]);
    let tree = &direct.tree_records[0];
    assert_eq!(direct.node_to_tree(root).unwrap()[&tree.node], TreeId(0));
    assert_eq!(tree.sentinel_edge, Some(direct.view(root).edges[2]));

    let decoration = direct.ordered_graph.nodes[0].packing_decoration;
    assert!(!decoration.label_position_fixed);
    assert!(!decoration.icon_position_fixed);
    assert!(direct.node_state[0].herd.is_none());
    assert!(direct.node_state[0].loop_offsets.is_none());
    assert!(direct.node_state[0].long_distance_neighbors.is_empty());
    assert!(!direct.ordered_graph.edges[cloned_first].is_curve);
    assert!(direct.view(root).entities.common_uncle_siblings.is_none());
    report(
        "independent clone",
        json!({
            "sourceX": original_x,
            "clonedX": direct.edge_routes[&cloned_first][0].x,
            "sourceStroke": original_stroke,
            "clonedStroke": direct_stroke,
            "vessels": ids(&direct, &[cluster.vessel.unwrap(), sequence.vessel.unwrap()]),
            "tree": direct.ordered_graph.nodes[tree.node].id,
        }),
    );
}

fn detached_edges(graph: &mut GraphArena, active: usize) {
    let root = graph.root();
    graph.view_mut(root).edges.truncate(active);
    for node in &mut graph.ordered_graph.nodes {
        node.incident_edges.retain(|&edge| edge < active);
    }
}

#[test]
fn source_clone_rejects_distinct_auxiliary_records_and_ownership_aliases() {
    let mut cluster_collision = raw_graph(&[1, 1], &[], &[0]);
    cluster_collision.ordered_graph.nodes[1].width = 20.0;
    cluster(&mut cluster_collision, 1, &[], None);

    let mut sequence_collision = raw_graph(&[1, 2, 3, 1], &[], &[0, 1, 2]);
    sequence_collision.ordered_graph.nodes[3].width = 20.0;
    sequence(&mut sequence_collision, 3, &[1, 2], None);

    let mut self_cluster = raw_graph(&[1], &[], &[]);
    cluster(&mut self_cluster, 0, &[], Some(0));

    let mut self_sequence = raw_graph(&[2, 3, 1], &[], &[0, 1]);
    sequence(&mut self_sequence, 2, &[0, 1], Some(2));

    let mut tree_collision = raw_graph(&[1, 2, 2], &[[0, 1]], &[0, 1]);
    tree_collision.ordered_graph.nodes[2].width = 20.0;
    tree_collision.ordered_graph.edges[0].id = 3;
    tree(&mut tree_collision, 0, 2, 0);

    let mut edge_collision = raw_graph(&[1, 2], &[[0, 1], [0, 1]], &[0, 1]);
    detached_edges(&mut edge_collision, 1);
    edge_collision.ordered_graph.edges[0].id = 3;
    edge_collision.ordered_graph.edges[1].id = 3;
    edge_collision.ordered_graph.edges[1].min_width = 1.0;
    tree(&mut edge_collision, 0, 1, 1);

    let mut auxiliary_tree = raw_graph(&[1, 2], &[[0, 1]], &[0]);
    detached_edges(&mut auxiliary_tree, 0);
    cluster(&mut auxiliary_tree, 1, &[], None);
    auxiliary_tree.ordered_graph.edges[0].id = 3;
    tree(&mut auxiliary_tree, 0, 1, 0);

    let mut duplicate_owners = raw_graph(&[1, 2, 3, 3], &[[0, 2], [1, 3]], &[0, 1]);
    detached_edges(&mut duplicate_owners, 0);
    duplicate_owners.ordered_graph.edges[0].id = 4;
    duplicate_owners.ordered_graph.edges[1].id = 5;
    tree(&mut duplicate_owners, 0, 2, 0);
    tree(&mut duplicate_owners, 1, 3, 1);

    for (name, original, direct, codec_want) in [
        (
            "cluster vessel",
            cluster_collision,
            CloneError::AuxiliaryNodeId("cluster vessel", 1),
            "node ID 1 has inconsistent repeated records",
        ),
        (
            "sequence vessel",
            sequence_collision,
            CloneError::AuxiliaryNodeId("sequence vessel", 1),
            "node ID 1 has inconsistent repeated records",
        ),
        (
            "cluster contains itself",
            self_cluster,
            CloneError::SelfContainingGroup("cluster", 1),
            "cluster 1 cannot contain itself",
        ),
        (
            "sequence contains itself",
            self_sequence,
            CloneError::SelfContainingGroup("sequence", 1),
            "sequence 1 cannot contain itself",
        ),
        (
            "tree node",
            tree_collision,
            CloneError::AuxiliaryNodeId("tree node", 2),
            "node ID 2 has inconsistent repeated records",
        ),
        (
            "tree sentinel edge",
            edge_collision,
            CloneError::TreeSentinelId(3),
            "edge ID 3 has inconsistent repeated records",
        ),
        (
            "tree node repeats grouping vessel record",
            auxiliary_tree,
            CloneError::TreeNodeRepeatsAuxiliary(2),
            "tree node 2 repeats a non-top-level node record",
        ),
        (
            "duplicate tree ownership",
            duplicate_owners,
            CloneError::DuplicateTreeOwner(3),
            "tree node 3 has more than one tree owner",
        ),
    ] {
        let before = wire(&original);
        let legacy = codec(&before)
            .err()
            .unwrap_or_else(|| panic!("{name}: expected codec failure"));
        assert!(legacy.to_string().contains(codec_want), "{name}: {legacy}");
        let error = cloned(&original)
            .err()
            .unwrap_or_else(|| panic!("{name}: expected clone failure"));
        assert_eq!(error, direct, "{name}");
        assert_eq!(
            wire(&original),
            before,
            "{name}: failed clone changed the source"
        );
        report(name, json!([error.to_string(), codec_want]));
    }
}

#[test]
fn source_clone_rejects_container_children_and_hub_spokes_with_aliases() {
    let mut aliased_child = raw_graph(&[1, 1], &[], &[0]);
    aliased_child
        .containers_mut(aliased_child.root())
        .insert(None, vec![1]);
    let mut detached_child = raw_graph(&[1], &[], &[]);
    cluster(&mut detached_child, 0, &[], None);
    detached_child
        .containers_mut(detached_child.root())
        .insert(None, vec![0]);
    let mut aliased_spoke = raw_graph(&[1, 2, 2], &[], &[0, 1]);
    hub(&mut aliased_spoke, 0, vec![2]);

    for (name, original, direct, codec_want) in [
        (
            "container child distinct same-ID alias",
            aliased_child,
            CloneError::ContainerChild,
            "missing from g.Nodes but is a child",
        ),
        (
            "container child inactive grouping vessel",
            detached_child,
            CloneError::ContainerChild,
            "container 0 has node 1 which is missing from g.Nodes",
        ),
        (
            "hub spoke distinct same-ID alias",
            aliased_spoke,
            CloneError::HubSpoke,
            "missing from g.Nodes but is a spoke",
        ),
    ] {
        let legacy = GraphArena::marshal_source_graph(Some((&original, original.root())), CONTEXT)
            .and_then(|bytes| codec(&bytes))
            .err()
            .unwrap_or_else(|| panic!("{name}: expected codec failure"));
        assert!(legacy.to_string().contains(codec_want), "{name}: {legacy}");
        let error = cloned(&original)
            .err()
            .unwrap_or_else(|| panic!("{name}: expected clone failure"));
        assert_eq!(error, direct, "{name}");
        report(name, json!([error.to_string(), codec_want]));
    }
}
