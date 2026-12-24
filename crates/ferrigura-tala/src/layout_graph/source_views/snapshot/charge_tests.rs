// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/charge_snapshot_test.go.

use std::sync::Arc;

use super::super::{
    ClusterView, Direction, HerdAssignment, HerdId, HierarchyView, NodeState, SequenceView,
    SourceEdgeAbduction, TreeView, tests::arena,
};
use super::*;
use crate::go_rand::GoRand;
use crate::layout_graph::{LayoutEdge, LayoutNode};
use crate::{Point, limits::Cancellation};

struct Fixture {
    graph: GraphArena,
    empty_node: LayoutNode,
    empty_edge: LayoutEdge,
}

impl Fixture {
    fn new() -> Self {
        let mut graph = arena(2, &[[0, 1]]);
        let root = graph.root();
        let empty_edge = graph.ordered_graph.edges.pop().unwrap();
        graph.edge_preflight_slots.pop();
        let mut empty_node = graph.ordered_graph.nodes.pop().unwrap();
        empty_node.incident_edges.clear();
        graph.ordered_graph.nodes.clear();
        graph.ordered_graph.roots.clear();
        graph.node_state.clear();
        graph.view_mut(root).nodes.clear();
        graph.view_mut(root).edges.clear();
        graph.containers_mut(root).clear();
        Self {
            graph,
            empty_node,
            empty_edge,
        }
    }

    fn node(&mut self, rng: &mut GoRand) -> usize {
        let slot = self.graph.node_state.len();
        let mut record = self.empty_node.clone();
        record.id = i64::try_from(slot + 1).unwrap();
        record.input_index = slot;
        record.absolute_id.clear();
        record.width = 10. + draw(rng, 40);
        record.height = 10. + draw(rng, 40);
        self.graph.ordered_graph.nodes.push(record);
        self.graph.node_state.push(NodeState {
            top_left: Some(Point {
                x: draw(rng, 500),
                y: draw(rng, 500),
            }),
            source_shape_is_unset: true,
            ..NodeState::default()
        });
        slot
    }

    fn edge(&mut self, from: usize, to: usize, active: bool) -> usize {
        let slot = self.graph.ordered_graph.edges.len();
        let root = self.graph.root();
        let mut record = self.empty_edge.clone();
        record.id = 0;
        record.absolute_id.clear();
        record.from = from;
        record.to = to;
        record.target_arrow = false;
        self.graph.push_source_edge(record);
        if active {
            self.graph.view_mut(root).edges.push(slot);
            self.graph.ordered_graph.nodes[from]
                .incident_edges
                .push(slot);
            if from != to {
                self.graph.ordered_graph.nodes[to].incident_edges.push(slot);
            }
        }
        slot
    }

    fn existing_node(&self, rng: &mut GoRand) -> usize {
        rng.int31n(self.graph.node_state.len())
    }
}

fn draw(rng: &mut GoRand, bound: usize) -> f64 {
    f64::from(u32::try_from(rng.int31n(bound)).unwrap())
}

fn charge_snapshot_fixture(rng: &mut GoRand) -> GraphArena {
    let mut fixture = Fixture::new();
    let root = fixture.graph.root();
    let entities = fixture.graph.view(root).entities;
    let count = 2 + rng.int31n(10);
    for _ in 0..count {
        let slot = fixture.node(rng);
        fixture.graph.node_state[slot].graph = Some(root);
        fixture.graph.view_mut(root).nodes.push(slot);
    }
    for _ in 0..rng.int31n(4) {
        let container = fixture.existing_node(rng);
        let child = fixture.node(rng);
        fixture.graph.ordered_graph.nodes[child].parent = Some(container);
        fixture
            .graph
            .containers_mut(root)
            .entry(Some(container))
            .or_default()
            .push(child);
    }
    for _ in 0..rng.int31n(6) {
        let from = fixture.existing_node(rng);
        let to = fixture.existing_node(rng);
        let edge = fixture.edge(from, to, true);
        let len = 1 + rng.int31n(3);
        let mut points = Vec::with_capacity(4 + rng.int31n(4));
        for i in 0..len {
            let p = f64::from(u32::try_from(i).unwrap());
            points.push(Point { x: p, y: p });
        }
        fixture.graph.edge_routes.insert(edge, points);
        if rng.int31n(3) == 0 {
            let vessel = fixture.node(rng);
            let graph = &mut fixture.graph;
            let cluster = ClusterId(graph.cluster_records.len());
            graph.cluster_records.push(ClusterView {
                owner: Some(root),
                vessel: Some(vessel),
                nodes: vec![from].into(),
                abductions: vec![SourceEdgeAbduction {
                    identity: SourceEdgeAbduction::new_identity(),
                    edge,
                    original_from: Some(from),
                    original_to: Some(to),
                    current_from: Some(from),
                    current_to: Some(to),
                }]
                .into(),
                ..ClusterView::default()
            });
            graph.clusters_mut(root).insert(vessel, cluster);
            graph.node_state[from].cluster = Some(cluster);
        }
    }
    if rng.int31n(2) == 0 {
        let vessel = fixture.node(rng);
        let member = fixture.existing_node(rng);
        let second = fixture.node(rng);
        fixture.graph.sequence_records.push(SequenceView {
            owner: Some(root),
            vessel: Some(vessel),
            nodes: vec![member, second].into(),
            ..SequenceView::default()
        });
        fixture
            .graph
            .sequences_mut(root)
            .insert(vessel, SequenceId(0));
    }
    if rng.int31n(2) == 0 {
        let leaf = fixture.node(rng);
        let sentinel = fixture.edge(0, leaf, false);
        fixture.graph.tree_records.extend([
            TreeView {
                node: leaf,
                parent: Some(TreeId(1)),
                children: Default::default(),
                sentinel_edge: Some(sentinel),
                orientation: None,
            },
            TreeView {
                node: 0,
                parent: None,
                children: vec![TreeId(0)].into(),
                sentinel_edge: None,
                orientation: None,
            },
        ]);
        fixture
            .graph
            .trees_mut(root)
            .insert(None, vec![TreeId(1)].into());
        let index = fixture
            .graph
            .tables
            .node_to_tree
            .insert([(leaf, TreeId(0))].into_iter().collect());
        fixture.graph.view_mut(root).entities.node_to_tree = Some(index);
    }
    if rng.int31n(2) == 0 {
        let last = fixture.graph.node_state.len() - 1;
        let extra = fixture.node(rng);
        fixture
            .graph
            .tables
            .hubs
            .get_mut(entities.hubs)
            .insert(0, vec![last, extra].into());
    }
    if rng.int31n(2) == 0 {
        let extra = fixture.node(rng);
        let row = fixture
            .graph
            .tables
            .common_uncle_siblings
            .insert([(1, Arc::new(vec![0, extra].into()))].into_iter().collect());
        fixture.graph.view_mut(root).entities.common_uncle_siblings = Some(row);
    }
    if rng.int31n(2) == 0 {
        let extra = fixture.node(rng);
        fixture
            .graph
            .directions_mut(root)
            .extend([(Some(0), Direction::Left), (Some(extra), Direction::Right)]);
    }
    if rng.int31n(2) == 0 {
        let opposite = fixture.node(rng);
        fixture.graph.herd_records.push(HerdAssignment {
            opposite_side_paired: [opposite].into(),
            same_side_paired: [0].into(),
            ..HerdAssignment::default()
        });
        fixture.graph.node_state[1].herd = Some(HerdId(0));
    }
    if rng.int31n(2) == 0 {
        let extra = fixture.node(rng);
        fixture.graph.hierarchy_records.push(HierarchyView {
            levels: [(extra, 1), (0, 0)].into_iter().collect(),
            level_count: 0,
        });
        fixture.graph.node_state[0].hierarchy = Some(HierarchyId(0));
    }
    if rng.int31n(3) == 0 {
        let extra = fixture.node(rng);
        fixture.graph.node_state[0].nears.insert(extra);
        fixture.graph.node_state[extra].nears.insert(0);
    }
    fixture.graph
}

fn work(limit: i64) -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "PlaceTrees", limit).unwrap()
}

#[test]
fn source_topology_charge_matches_captured_snapshot_at_every_original_work_limit() {
    let mut rng = GoRand::new(0x7A1A3C);
    for iteration in 0..200 {
        let mut graph = charge_snapshot_fixture(&mut rng);
        let root = graph.root();
        let mut probe = rng.int31n(graph.node_state.len());
        if rng.int31n(4) == 0 {
            probe = graph.node_state.len();
        }
        let mut full = work(1 << 40);
        let _: bool = graph
            .topology_transaction_with_probe(root, &mut full, probe, |_, _, tracked| {
                Ok::<_, SnapshotError>(tracked)
            })
            .unwrap();
        let total = full.used();
        let mut checkpoints = Vec::new();
        for limit in 0..=total + 1 {
            let mut capturing = work(limit);
            let mut charging = work(limit);
            let full = graph.topology_transaction_with_probe(
                root,
                &mut capturing,
                probe,
                |_, _, tracked| Ok::<_, SnapshotError>(tracked),
            );
            let plan = graph.charge_topology_snapshot(root, &mut charging, Some(probe));
            assert_eq!(plan, full, "iteration {iteration} limit {limit}");
            assert_eq!(
                charging.used(),
                capturing.used(),
                "iteration {iteration} limit {limit}"
            );
            checkpoints.push((capturing.used(), full.ok()));
        }
        let probe_id = graph
            .ordered_graph
            .nodes
            .get(probe)
            .map_or(9999, |node| node.id);
        println!(
            "TALA_TOPOLOGY_CHARGE {}",
            serde_json::json!([iteration, total, probe_id, checkpoints])
        );
    }
}
