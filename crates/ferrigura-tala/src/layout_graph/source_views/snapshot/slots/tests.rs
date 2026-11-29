// SPDX-License-Identifier: MPL-2.0
// Source case: D2 b463ea5, internal/layoutgraph/snapshot_slots_test.go.

use std::collections::HashMap;

use super::{BodyGeometry, SnapshotSlots};
use crate::Point;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::tests::arena;

#[test]
fn source_snapshot_slots_ignore_stale_hints_and_value_copies() {
    const NODES: usize = 64;
    let mut random = GoRand::new(7);
    let mut arena = arena(NODES, &[]);
    for node in 0..NODES {
        let value = f64::from(u32::try_from(node).unwrap());
        arena.ordered_graph.nodes[node].width = 10.0 + value;
        arena.ordered_graph.nodes[node].height = 20.0 + value;
        arena.node_state[node].top_left = Some(Point {
            x: value,
            y: 2.0 * value,
        });
        arena.node_state[node].position_identity = 1 + u64::try_from(node).unwrap();
    }

    for trial in 0..200 {
        let mut captured = Vec::new();
        for _ in 0..3 {
            let mut slots = SnapshotSlots::with_capacity(0);
            let mut reference = HashMap::new();
            for node in 0..NODES {
                if random.int31n(3) == 0 {
                    continue;
                }
                assert!(!slots.recorded_during_capture(&arena, node));
                reference.insert(node, slots.len());
                slots.add(&arena, node);
                assert!(slots.recorded_during_capture(&arena, node));
            }
            captured.push((slots, reference));
        }
        for state in &arena.node_state[..NODES] {
            let hint = &state.snapshot_slot;
            match random.int31n(4) {
                0 => hint.set(i32::try_from(random.int31n(80)).unwrap() - 8),
                1 => hint.set(0),
                _ => {}
            }
        }
        let copied = random.int31n(NODES);
        arena.node_state.push(arena.node_state[copied].clone());
        arena
            .ordered_graph
            .nodes
            .push(arena.ordered_graph.nodes[copied].clone());
        for (index, (slots, reference)) in captured.iter().enumerate() {
            let mut observed = Vec::new();
            for node in 0..NODES {
                let slot = slots.slot_of(&arena, Some(node));
                assert_eq!(
                    slot,
                    reference.get(&node).copied(),
                    "{trial}/{index}/{node}"
                );
                let geometry = slots.lookup(&arena, Some(node));
                assert_eq!(geometry.is_some(), slot.is_some());
                if let Some(geometry) = geometry {
                    assert!(geometry == BodyGeometry::capture(&arena, node));
                }
                observed.push(slot);
            }
            assert_eq!(slots.slot_of(&arena, Some(NODES)), None);
            assert_eq!(slots.slot_of(&arena, None), None);
            println!(
                "TALA_SOURCE_GRAPH_HINTS {}",
                serde_json::json!(["snapshot slots", trial, index, copied, observed])
            );
        }
        arena.node_state.pop();
        arena.ordered_graph.nodes.pop();
    }
}
