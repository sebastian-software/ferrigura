// SPDX-License-Identifier: MPL-2.0
// Source case: D2 b463ea5, internal/placementcost/edge_length_inline_test.go.

use super::ScoringAncestry;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, SequenceId, SequenceView, tests::arena,
};

#[test]
fn source_scoring_ancestry_matches_native_descendant_lookup() {
    const NODES: usize = 12;
    let mut random = GoRand::new(3);
    let mut ancestry = ScoringAncestry::default();
    for trial in 0..300 {
        let mut arena = arena(NODES, &[]);
        for node in 0..NODES - 1 {
            let parent = node + 1 + random.int31n(NODES - node - 1);
            let relation = random.int31n(5);
            match relation {
                0 => arena.ordered_graph.nodes[node].parent = Some(parent),
                1 | 2 => {
                    let id = ClusterId(arena.cluster_records.len());
                    arena.cluster_records.push(ClusterView {
                        vessel: (relation == 1).then_some(parent),
                        ..ClusterView::default()
                    });
                    arena.node_state[node].cluster = Some(id);
                }
                _ => {}
            }
            let extra_sequence =
                random.int31n(4) == 0 && arena.ordered_graph.nodes[node].parent.is_none();
            if relation == 3 || extra_sequence {
                let id = SequenceId(arena.sequence_records.len());
                arena.sequence_records.push(SequenceView {
                    vessel: Some(parent),
                    ..SequenceView::default()
                });
                arena.node_state[node].sequence = Some(id);
            }
        }
        for node in 0..NODES {
            ancestry.capture(&arena, node);
            assert!(ancestry.complete);
            let mut found = Vec::with_capacity(NODES + 1);
            for ancestor in std::iter::once(None).chain((0..NODES).map(Some)) {
                let result = ancestry.contains(&arena, ancestor);
                assert_eq!(
                    result,
                    ancestor.is_none_or(|ancestor| arena.is_descendant_of(node, ancestor)),
                    "trial {trial}, node {node}, ancestor {ancestor:?}"
                );
                found.push(result);
            }
            println!(
                "TALA_SOURCE_SCORING_ANCESTRY {}",
                serde_json::json!([
                    trial,
                    node + 1,
                    ancestry
                        .chain
                        .iter()
                        .map(|&node| node + 1)
                        .collect::<Vec<_>>(),
                    found
                ])
            );
        }
    }
}
