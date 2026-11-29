// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/lifecycle_reset_test.go.

use std::collections::{HashMap, HashSet};

use serde_json::json;

use super::super::{ClusterResetRow, ClusterResetScope, RetiredVessels};
use super::{ClusterId, ClusterView, GraphArena, SourceEdgeAbduction, arena};

struct RawScope {
    clusters: HashMap<Option<usize>, Option<ClusterId>>,
    nodes: Vec<Option<usize>>,
    children: HashMap<usize, Vec<Option<usize>>>,
    // Native nears stores real node slots. This tracks the extra nil key in
    // the raw Go fixtures without representing it as an authored node.
    nil_nears: HashSet<usize>,
    filter_calls: usize,
}

impl RawScope {
    fn reset(&mut self, graph: &mut GraphArena) {
        let rows: Vec<_> = self
            .clusters
            .iter()
            .map(|(&vessel, &cluster)| ClusterResetRow { vessel, cluster })
            .collect();
        graph.reset_cluster_rows(rows.into_iter(), self);
    }

    fn check(
        &mut self,
        name: &str,
        graph: &mut GraphArena,
        containers: &[usize],
        want_filter_calls: usize,
    ) {
        let node_backing = (self.nodes.as_ptr(), self.nodes.capacity());
        let child_backings: Vec<_> = containers
            .iter()
            .map(|key| (self.children[key].as_ptr(), self.children[key].capacity()))
            .collect();

        self.reset(graph);

        let same_node_backing = (self.nodes.as_ptr(), self.nodes.capacity()) == node_backing;
        let same_child_backings: Vec<_> = containers
            .iter()
            .zip(child_backings)
            .map(|(key, original)| {
                let children = &self.children[key];
                (children.as_ptr(), children.capacity()) == original
            })
            .collect();
        assert_eq!(self.filter_calls, want_filter_calls);
        assert!(same_node_backing && same_child_backings.iter().all(|&same| same));
        assert!(self.clusters.is_empty());

        let view = graph.root();
        let id = |slot: usize| graph.ordered_graph.nodes[slot].id;
        let active: Vec<_> = self.nodes.iter().map(|slot| slot.map(id)).collect();
        let children: Vec<_> = containers
            .iter()
            .map(|key| {
                let row: Vec<_> = self.children[key].iter().map(|slot| slot.map(id)).collect();
                json!([id(*key), row])
            })
            .collect();
        let nodes: Vec<_> = graph
            .node_state
            .iter()
            .enumerate()
            .map(|(slot, state)| {
                let mut near: Vec<_> = state.nears.iter().copied().map(id).map(Some).collect();
                if self.nil_nears.contains(&slot) {
                    near.push(None);
                }
                near.sort_unstable();
                json!([
                    id(slot),
                    state.graph == Some(view),
                    graph.ordered_graph.nodes[slot].parent.map(id),
                    state.is_cluster_vessel,
                    state.cluster.is_some(),
                    near,
                    true
                ])
            })
            .collect();
        let endpoints: Vec<_> = graph
            .ordered_graph
            .edges
            .iter()
            .map(|edge| [id(edge.from), id(edge.to)])
            .collect();
        println!(
            "TALA_SOURCE_RESET_RAW {}",
            json!([
                name,
                active,
                children,
                nodes,
                endpoints,
                self.clusters.len(),
                same_node_backing,
                same_child_backings
            ])
        );
    }
}

impl ClusterResetScope for RawScope {
    fn filter(&mut self, arena: &mut GraphArena, retired: RetiredVessels) {
        self.filter_calls += 1;
        let states = &arena.node_state;
        let clusters = &self.clusters;
        let survives = |slot: &Option<usize>| {
            !slot.is_some_and(|node| {
                retired.removes(node, states, || {
                    clusters.get(&Some(node)).is_some_and(Option::is_some)
                })
            })
        };
        self.nodes.retain(survives);
        for children in self.children.values_mut() {
            children.retain(survives);
        }
    }

    fn clear_clusters(&mut self, _arena: &mut GraphArena) {
        self.clusters.clear();
    }

    fn remove_nil_near(&mut self, node: usize) {
        self.nil_nears.remove(&node);
    }
}

fn nil_key_cluster(graph: &mut GraphArena, node: usize, to: bool) {
    graph.node_state[node].cluster = Some(ClusterId(0));
    graph.cluster_records.push(ClusterView {
        owner: Some(graph.root()),
        nodes: vec![node].into(),
        abductions: vec![SourceEdgeAbduction {
            identity: SourceEdgeAbduction::new_identity(),
            edge: 0,
            original_from: (!to).then_some(node),
            original_to: to.then_some(node),
            current_from: None,
            current_to: None,
        }]
        .into(),
        ..ClusterView::default()
    });
}

#[test]
fn source_reset_clusters_legacy_bulk_filter_branches() {
    let [ordinary, vessel, stale, root] = [0, 1, 2, 3];
    let mut graph = arena(4, &[]);
    let view = graph.root();
    graph.node_state[vessel].is_cluster_vessel = true;
    graph.ordered_graph.nodes[vessel].parent = Some(root);
    graph.cluster_records.push(ClusterView {
        owner: Some(view),
        vessel: Some(vessel),
        ..ClusterView::default()
    });
    let mut raw = RawScope {
        clusters: [(Some(vessel), Some(ClusterId(0))), (Some(stale), None)].into(),
        nodes: vec![Some(ordinary), Some(vessel), Some(stale), Some(vessel)],
        children: [(
            root,
            vec![Some(vessel), Some(ordinary), Some(stale), Some(vessel)],
        )]
        .into(),
        nil_nears: HashSet::new(),
        filter_calls: 0,
    };
    raw.check("one retired vessel", &mut graph, &[root], 1);
    assert_eq!(raw.nodes, [Some(ordinary), Some(stale)]);
    assert_eq!(raw.children[&root], [Some(ordinary), Some(stale)]);
    assert_eq!(graph.node_state[stale].graph, Some(view));
    assert_eq!(graph.node_state[vessel].graph, None);
    assert_eq!(graph.ordered_graph.nodes[vessel].parent, None);
    assert!(!graph.node_state[vessel].is_cluster_vessel);

    let [ordinary, member, keep, stale, root] = [0, 1, 2, 3, 4];
    let mut graph = arena(5, &[[ordinary, keep]]);
    nil_key_cluster(&mut graph, member, false);
    let mut raw = RawScope {
        clusters: [(Some(stale), None), (None, Some(ClusterId(0)))].into(),
        nodes: vec![Some(ordinary), None, Some(stale), Some(member), Some(keep)],
        children: [(
            root,
            vec![None, Some(stale), Some(ordinary), Some(member), Some(keep)],
        )]
        .into(),
        nil_nears: [member].into(),
        filter_calls: 0,
    };
    let before_nodes = raw.nodes.clone();
    let before_children = raw.children.clone();
    raw.check("zero retired vessels", &mut graph, &[root], 0);
    assert_eq!(raw.nodes, before_nodes);
    assert_eq!(raw.children, before_children);
    assert_eq!(graph.node_state[member].cluster, None);
    assert!(!raw.nil_nears.contains(&member));
    assert_eq!(graph.ordered_graph.edges[0].from, member);
    assert_eq!(graph.node_state[stale].graph, Some(graph.root()));
}

#[test]
fn source_reset_clusters_legacy_single_entry_edge_cases() {
    let stale = 0;
    let mut graph = arena(1, &[]);
    graph.node_state[stale].is_cluster_vessel = true;
    let mut raw = RawScope {
        clusters: [(Some(stale), None)].into(),
        nodes: vec![Some(stale)],
        children: HashMap::new(),
        nil_nears: HashSet::new(),
        filter_calls: 0,
    };
    raw.check("nil value", &mut graph, &[], 0);
    assert_eq!(raw.nodes, [Some(stale)]);
    assert_eq!(graph.node_state[stale].graph, Some(graph.root()));
    assert!(graph.node_state[stale].is_cluster_vessel);

    let [ordinary, member, keep] = [0, 1, 2];
    let mut graph = arena(3, &[[ordinary, keep]]);
    nil_key_cluster(&mut graph, member, true);
    let mut raw = RawScope {
        clusters: [(None, Some(ClusterId(0)))].into(),
        nodes: vec![Some(ordinary), Some(member), Some(keep)],
        children: HashMap::new(),
        nil_nears: [member].into(),
        filter_calls: 0,
    };
    raw.check("nil key", &mut graph, &[], 0);
    assert_eq!(raw.nodes, [Some(ordinary), Some(member), Some(keep)]);
    assert_eq!(graph.node_state[member].cluster, None);
    assert!(!raw.nil_nears.contains(&member));
    assert_eq!(graph.ordered_graph.edges[0].to, member);
}
