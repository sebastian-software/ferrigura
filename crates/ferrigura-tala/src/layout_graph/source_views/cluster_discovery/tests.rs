// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/grouping/cluster_discovery_parity_test.go.

use super::*;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::{SequenceView, SourceEdgeAbduction, tests::arena};
use crate::limits::Cancellation;

fn work() -> WorkGuard<'static> {
    WorkGuard::new(
        Cancellation::None,
        "cluster discovery parity",
        1_000_000_000,
    )
    .unwrap()
}

#[test]
fn discovery_matches_the_legacy_scan_for_asymmetric_incidence_and_arrowheads() {
    for seed in 0..100 {
        let mut rng = GoRand::new(seed);
        let arrowheads = ["", "none", "triangle", "diamond"];
        let fixture: Vec<_> = (0..40)
            .map(|_| {
                let from = rng.int31n(12);
                let to = rng.int31n(12);
                let names = [arrowheads[rng.int31n(4)], arrowheads[rng.int31n(4)]];
                let remove_inbound = from != to && rng.int31n(4) == 0;
                let column = rng.int31n(9) == 0;
                ([from, to], names, remove_inbound, column)
            })
            .collect();
        let mut graph = arena(
            12,
            &fixture.iter().map(|(pair, ..)| *pair).collect::<Vec<_>>(),
        );
        let view = graph.root();
        for (slot, &([_, to], names, remove_inbound, column)) in fixture.iter().enumerate() {
            graph.edge_arrowheads.insert(slot, names.map(str::to_owned));
            if remove_inbound {
                graph.remove_edge_incidence(to, slot);
            }
            if column {
                graph
                    .sequence_edge_facts
                    .entry(slot)
                    .or_default()
                    .table_column = true;
            }
        }
        let index = ClusterDiscovery::build(&graph, view, &[], &mut work()).unwrap();

        type Legacy<'a> = ([usize; 5], HashSet<&'a str>, HashSet<&'a str>);
        let legacy: Vec<Legacy<'_>> = (0..12)
            .map(|node| {
                let mut counts = [0; 5];
                let mut source = HashSet::new();
                let mut target = HashSet::new();
                for &([from, to], [left, right], ..) in &fixture {
                    counts[0] += usize::from(from == node);
                    counts[1] += usize::from(to == node);
                    if from != node && to != node {
                        continue;
                    }
                    let bits = usize::from(!matches!(left, "" | "none"))
                        + usize::from(!matches!(right, "" | "none"));
                    counts[2 + bits] += 1;
                    if from == node {
                        source.insert(left);
                        target.insert(right);
                    } else {
                        source.insert(right);
                        target.insert(left);
                    }
                }
                (counts, source, target)
            })
            .collect();

        for node in 0..12 {
            let info = &index.infos[&node];
            let mut neighbors = Vec::new();
            let mut to_table_column = false;
            for &edge in &graph.ordered_graph.nodes[node].incident_edges {
                let ([from, to], _, _, column) = fixture[edge];
                let neighbor = Some(if from == node { to } else { from });
                if !neighbors.contains(&neighbor) {
                    neighbors.push(neighbor);
                }
                to_table_column |= column;
            }
            assert_eq!(info.neighbors, neighbors, "seed {seed} node {node}");
            assert_eq!(info.to_table_column, to_table_column);
            let (counts, source, target) = &legacy[node];
            assert_eq!(
                [
                    info.signature.from,
                    info.signature.to,
                    info.signature.undirected,
                    info.signature.directed,
                    info.signature.bidirectional
                ],
                *counts,
            );
            assert_eq!(
                info.signature
                    .from_arrowheads
                    .iter()
                    .map(String::as_str)
                    .collect::<HashSet<_>>(),
                *source
            );
            assert_eq!(
                info.signature
                    .to_arrowheads
                    .iter()
                    .map(String::as_str)
                    .collect::<HashSet<_>>(),
                *target
            );

            for (other, (other_counts, other_source, other_target)) in legacy.iter().enumerate() {
                let expected = counts[..2] == other_counts[..2]
                    && [counts[2], counts[4]] == [other_counts[2], other_counts[4]]
                    && counts[2..].iter().filter(|&&count| count > 0).count() <= 1
                    && other_counts[2..].iter().filter(|&&count| count > 0).count() <= 1
                    && source == other_source
                    && target == other_target;
                assert_eq!(
                    info.signature.matches(&index.infos[&other].signature),
                    expected,
                    "seed {seed} nodes {node}/{other}"
                );
            }
        }
    }
}

#[test]
fn discovery_recovers_the_first_sequence_abduction_from_live_incidence() {
    let mut graph = arena(4, &[[0, 3]]);
    let view = graph.root();
    graph.view_mut(view).nodes = vec![0, 1];
    graph.containers_mut(view).insert(None, vec![0, 1]);
    graph.ordered_graph.nodes[1].incident_edges.push(0);
    let first = SourceEdgeAbduction {
        identity: SourceEdgeAbduction::new_identity(),
        edge: 0,
        original_from: None,
        original_to: None,
        current_from: Some(0),
        current_to: Some(3),
    };
    graph.sequence_records.push(SequenceView {
        vessel: Some(3),
        nodes: vec![2].into(),
        owner: Some(view),
        abductions: vec![
            first,
            SourceEdgeAbduction {
                original_to: Some(2),
                ..first
            },
        ]
        .into(),
        ..SequenceView::default()
    });
    graph.sequences_mut(view).insert(3, SequenceId(0));
    let index = ClusterDiscovery::build(&graph, view, &[], &mut work()).unwrap();
    assert_eq!(index.infos[&0].neighbors, [None]);
    assert_eq!(index.infos[&1].neighbors, [Some(0)]);
}

#[test]
fn discovery_excludes_a_container_only_when_its_descendant_edge_is_leaky() {
    for leaky in [false, true] {
        let mut graph = arena(3, &[if leaky { [1, 2] } else { [0, 1] }]);
        let view = graph.root();
        graph.view_mut(view).nodes = if leaky { vec![0, 1, 2] } else { vec![0, 1] };
        graph
            .containers_mut(view)
            .insert(None, if leaky { vec![0, 2] } else { vec![0] });
        graph.containers_mut(view).insert(Some(0), vec![1]);
        graph.ordered_graph.nodes[1].parent = Some(0);
        graph.node_state[0].is_container = true;
        let index = ClusterDiscovery::build(&graph, view, &[0], &mut work()).unwrap();
        assert_eq!(index.infos[&0].no_clustering, leaky);
    }
}

#[test]
fn accepted_cluster_updates_ordered_neighbors_including_asymmetric_observers() {
    use crate::layout_graph::{Arrangement, source_views::ClusterView};

    let mut graph = arena(5, &[[0, 2], [2, 3], [1, 2]]);
    let view = graph.root();
    graph.ordered_graph.nodes[4].incident_edges.push(0);
    let mut work = work();
    let mut index = ClusterDiscovery::build(&graph, view, &[], &mut work).unwrap();
    assert_eq!(index.infos[&2].neighbors, [Some(0), Some(3), Some(1)]);
    assert_eq!(index.infos[&4].neighbors, [Some(0)]);

    let cluster = graph
        .install_cluster(
            view,
            100,
            ClusterView {
                nodes: vec![0, 1].into(),
                arrangement: Some(Arrangement::Row),
                desired_arrangement: Some(Arrangement::Row),
                ..ClusterView::default()
            },
        )
        .unwrap();
    let vessel = graph.cluster_records[cluster.0].vessel.unwrap();
    let edges = index
        .incident_edges(&graph.cluster_records[cluster.0].nodes, &mut work)
        .unwrap();
    graph
        .abduct_cluster_edges(cluster, &edges, &mut work)
        .unwrap();
    index
        .refresh_after_abduction(&graph, view, vessel, &edges, &mut work)
        .unwrap();

    let scan = |node: usize| {
        let mut neighbors = Vec::new();
        for &edge in &graph.ordered_graph.nodes[node].incident_edges {
            let slot = adjacent(&graph.ordered_graph.edges[edge], node);
            if !neighbors.contains(&Some(slot)) {
                neighbors.push(Some(slot));
            }
        }
        neighbors
    };
    assert_eq!(index.infos[&2].neighbors, scan(2));
    assert_eq!(index.infos[&4].neighbors, scan(4));
    assert_eq!(scan(2), [Some(vessel), Some(3)]);
    assert_eq!(scan(4), [Some(vessel)]);
}
