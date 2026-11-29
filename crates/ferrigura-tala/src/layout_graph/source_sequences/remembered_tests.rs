// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/{sequences,sequences_correctness}_test.go.

use super::*;
use crate::label_geometry::CaptionPosition;
use crate::layout_graph::StepPaint;
use crate::layout_graph::{Label, source_views::SequenceEdgeFacts};
use serde_json::json;

pub(super) fn fixture(first_size: [f64; 2]) -> GraphArena {
    let mut arena = graph(&[1, 2], &[[0, 1]], 40.0, 30.0);
    arena.ordered_graph.edges[0].id = 0;
    let [width, height] = first_size;
    arena.ordered_graph.nodes[0].width = width;
    arena.ordered_graph.nodes[0].height = height;
    for state in &mut arena.node_state {
        state.is_sequence_step = true;
    }
    arena
}

fn add(arena: &mut GraphArena, random: &mut GoRand) {
    add_sequences(arena, arena.root(), random, Cancellation::None).unwrap();
}

fn grouping(arena: &GraphArena, slot: usize) -> i64 {
    let sequence = arena.node_state[slot].sequence.unwrap();
    let vessel = arena.sequence_records[sequence.0].vessel.unwrap();
    arena.ordered_graph.nodes[vessel].id
}

fn grouped_pair(first_size: [f64; 2], random: &mut GoRand) -> GraphArena {
    let mut arena = fixture(first_size);
    add(&mut arena, random);
    assert_eq!(arena.sequences(arena.root()).len(), 1);
    arena
}

fn place_back_steps(arena: &mut GraphArena) {
    arena.cleanup_source_groups(arena.root()).unwrap();
}

fn insert_node(
    arena: &mut GraphArena,
    id: i64,
    size: [f64; 2],
    container: Option<usize>,
    is_step: bool,
) -> usize {
    let slot = arena.node_state.len();
    let [width, height] = size;
    let root = arena.root();
    arena.ordered_graph.nodes.push(LayoutNode {
        id,
        width,
        height,
        input_index: slot,
        absolute_id: id.to_string(),
        parent: container,
        children: Vec::new(),
        incident_edges: Vec::new(),
        direction: None,
        shape: Shape::Square,
        label: None,
        desired_width: None,
        desired_height: None,
        fixed_top_left: None,
        packing_decoration: Default::default(),
    });
    arena.node_state.push(NodeState {
        graph: Some(root),
        is_sequence_step: is_step,
        ..NodeState::default()
    });
    arena.view_mut(root).nodes.push(slot);
    arena
        .containers_mut(root)
        .entry(container)
        .or_default()
        .push(slot);
    if let Some(container) = container {
        arena.node_state[container].is_container = true;
    }
    slot
}

fn connect(arena: &mut GraphArena, from: usize, to: usize) -> usize {
    let slot = arena.ordered_graph.edges.len();
    arena.push_source_edge(LayoutEdge {
        id: 0,
        absolute_id: String::new(),
        from,
        to,
        source_arrow: false,
        target_arrow: false,
        reversed_for_layout: false,
        min_width: 0.0,
        min_height: 0.0,
        label: None,
        is_curve: false,
        border_radius: None,
    });
    let root = arena.root();
    arena.view_mut(root).edges.push(slot);
    arena.ordered_graph.nodes[from].incident_edges.push(slot);
    arena.ordered_graph.nodes[to].incident_edges.push(slot);
    slot
}

#[test]
fn sequence_can_be_rebuilt_after_cleanup() {
    let mut arena = grouped_pair([20.0, 10.0], &mut GoRand::new(1));
    let original = grouping(&arena, 0);
    place_back_steps(&mut arena);
    for node in &arena.ordered_graph.nodes[..2] {
        assert!(node.incident_edges.is_empty());
    }
    add(&mut arena, &mut GoRand::new(1));
    assert_eq!(arena.sequences(arena.root()).len(), 1);
    assert_eq!(grouping(&arena, 0), original);
    assert_eq!(grouping(&arena, 1), original);
}

#[test]
fn remembered_steps_keep_new_explicit_transition() {
    let mut random = GoRand::new(2);
    let mut arena = grouped_pair([20.0, 10.0], &mut random);
    place_back_steps(&mut arena);
    let added = connect(&mut arena, 0, 1);
    arena.sequence_edge_facts.insert(
        added,
        SequenceEdgeFacts {
            keep_explicit: true,
            ..SequenceEdgeFacts::default()
        },
    );
    add(&mut arena, &mut random);
    assert!(arena.sequences(arena.root()).is_empty());
    assert_eq!(arena.view(arena.root()).edges, [added]);
}

fn caption(
    node: &mut LayoutNode,
    text: &str,
    size: [f64; 2],
    position: serde_json::Value,
    fixed: bool,
) {
    let [width, height] = size;
    node.label = Some(Label {
        text: text.to_owned(),
        width,
        height,
    });
    node.packing_decoration.label_position =
        Some(serde_json::from_value::<CaptionPosition>(position).unwrap());
    node.packing_decoration.label_position_fixed = fixed;
}

#[test]
fn add_sequences_discards_all_stale_remembered_membership() {
    let mutations: [_; 8] = [
        (
            "later opaque sibling covers right caption",
            (|arena: &mut GraphArena| {
                arena.ordered_graph.nodes[0].width = 120.0;
                arena.ordered_graph.nodes[1].width = 120.0;
                caption(
                    &mut arena.ordered_graph.nodes[0],
                    "Middle",
                    [48.0, 21.0],
                    json!({"right":"middle"}),
                    false,
                );
                for (index, state) in arena.node_state[..2].iter_mut().enumerate() {
                    state.step_paint = Some(StepPaint {
                        order: index as i64 + 1,
                        z_index: 0,
                        opaque: true,
                    });
                }
            }) as fn(&mut GraphArena),
        ),
        ("reading direction changes", |arena: &mut GraphArena| {
            let root = arena.root();
            arena.directions_mut(root).insert(None, Direction::Bottom);
        }),
        ("exterior captions overlap", |arena: &mut GraphArena| {
            for node in &mut arena.ordered_graph.nodes[..2] {
                caption(node, "", [120.0, 15.0], json!({"top":"middle"}), true);
            }
        }),
        ("authored height changes", |arena: &mut GraphArena| {
            arena.ordered_graph.nodes[1].height = 20.0;
            arena.ordered_graph.nodes[1].desired_height = Some(20.0);
        }),
        ("shape changes", |arena: &mut GraphArena| {
            arena.node_state[1].is_sequence_step = false;
        }),
        ("container changes", |arena: &mut GraphArena| {
            let root = arena.root();
            let parent = insert_node(arena, 10, [100.0, 100.0], None, false);
            arena
                .containers_mut(root)
                .get_mut(&None)
                .unwrap()
                .retain(|&child| child != 1);
            arena.containers_mut(root).insert(Some(parent), vec![1]);
            arena.node_state[parent].is_container = true;
            arena.ordered_graph.nodes[1].parent = Some(parent);
        }),
        ("membership clears", |arena: &mut GraphArena| {
            arena.node_state[1].sequence = None
        }),
        ("membership is not contiguous", |arena: &mut GraphArena| {
            let root = arena.root();
            let other = insert_node(arena, 10, [20.0, 20.0], None, false);
            arena.containers_mut(root).insert(None, vec![0, other, 1]);
        }),
    ];
    for (name, mutate) in mutations {
        let mut arena = grouped_pair([40.0, 30.0], &mut GoRand::new(1));
        place_back_steps(&mut arena);
        mutate(&mut arena);
        add(&mut arena, &mut GoRand::new(1));
        assert!(arena.sequences(arena.root()).is_empty(), "{name}");
        assert!(
            arena.node_state[..2]
                .iter()
                .all(|node| node.sequence.is_none()),
            "{name}"
        );
    }
}

#[test]
fn add_sequences_does_not_resurrect_removed_remembered_step() {
    let mut arena = grouped_pair([40.0, 30.0], &mut GoRand::new(1));
    place_back_steps(&mut arena);
    let root = arena.root();
    arena.view_mut(root).nodes.retain(|&slot| slot != 1);
    arena.node_state[1].graph = None;
    assert!(arena.containers(root)[&None].contains(&1));
    add(&mut arena, &mut GoRand::new(1));
    assert!(arena.sequences(root).is_empty());
    assert!(
        !arena
            .view(root)
            .nodes
            .iter()
            .any(|&slot| slot == 1 || arena.ordered_graph.nodes[slot].id == 2)
    );
}

fn insert_steps(arena: &mut GraphArena, container: usize, first: i64) -> usize {
    let a = insert_node(arena, first, [40.0, 30.0], Some(container), true);
    let b = insert_node(arena, first + 1, [40.0, 30.0], Some(container), true);
    connect(arena, a, b);
    a
}

#[test]
fn add_sequences_reserves_remembered_ids_across_containers() {
    let mut arena = graph(&[100, 200], &[], 100.0, 100.0);
    let old_a = insert_steps(&mut arena, 1, 1);
    let old_b = insert_steps(&mut arena, 0, 3);
    let mut expected = GoRand::new(73);
    add(&mut arena, &mut GoRand::new(73));
    let old_ids = [grouping(&arena, old_a), grouping(&arena, old_b)];
    assert_eq!(old_ids, [expected.int63() as i64, expected.int63() as i64]);
    place_back_steps(&mut arena);
    let new_a = insert_steps(&mut arena, 1, 5);
    add(&mut arena, &mut GoRand::new(73));
    assert_eq!([grouping(&arena, old_a), grouping(&arena, old_b)], old_ids);
    let vessels: HashSet<_> = arena
        .sequences(arena.root())
        .keys()
        .map(|&vessel| arena.ordered_graph.nodes[vessel].id)
        .collect();
    assert_eq!(vessels.len(), 3);
    assert!(!old_ids.contains(&grouping(&arena, new_a)));
}
