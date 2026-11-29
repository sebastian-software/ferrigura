// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use crate::layout_graph::{Label, LayoutGraph};
use crate::limits::CancelReason;
use crate::node_shape::D2ShapeKind;
use crate::{Edge, Graph, Node};

fn node(id: String, width: f64, height: f64) -> Node {
    Node {
        id,
        parent_id: None,
        direction: None,
        is_group: false,
        shape: "rect".to_owned(),
        width,
        height,
        label: String::new(),
        label_width: 0.0,
        label_height: 0.0,
    }
}

fn edge(id: &str, from: usize, to: usize) -> Edge {
    Edge {
        id: id.to_owned(),
        source: format!("n{from}"),
        target: format!("n{to}"),
        source_arrow: false,
        target_arrow: false,
        label: id.to_owned(),
        label_width: 40.0,
        label_height: 20.0,
    }
}

fn atomicity_fixture() -> GraphArena {
    let input = Graph {
        direction: None,
        nodes: (0..32)
            .map(|index| node(format!("n{index}"), 40.0, 40.0))
            .collect(),
        edges: vec![edge("first", 0, 1), edge("second", 8, 9)],
    };
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input).unwrap());
    for (index, state) in arena.node_state.iter_mut().enumerate() {
        let index = u32::try_from(index).unwrap();
        state.top_left = Some(Point {
            x: f64::from(index % 8) * 300.0,
            y: f64::from(index / 8) * 300.0,
        });
    }
    arena.ordered_graph.nodes[0].label = Some(Label {
        text: "node label".to_owned(),
        width: 50.0,
        height: 20.0,
    });
    arena.set_decoration_positions(0, Some(0), Some(0));
    for (slot, height) in [20.0, 320.0].into_iter().enumerate() {
        arena.edge_routes.insert(
            slot,
            vec![
                Point { x: 40.0, y: height },
                Point {
                    x: 300.0,
                    y: height,
                },
            ],
        );
        arena.edge_labels.insert(slot, Default::default());
    }
    arena
}

fn positions(arena: &GraphArena) -> Vec<[Option<i8>; 2]> {
    arena
        .view(arena.root())
        .nodes
        .iter()
        .map(|&slot| [arena.label_position(slot), arena.icon_position(slot)])
        .collect()
}

#[test]
fn source_place_labels_restores_all_captions_at_the_overlap_limit() {
    let mut arena = atomicity_fixture();
    let view = arena.root();
    let before = positions(&arena);
    let edges = arena.edge_labels.clone();
    let mut used = None;

    let result = arena.source_place_labels_observed(view, Cancellation::None, 160, |boundary| {
        if let LabelBoundary::Work(work) = boundary {
            used = Some(work);
        }
    });

    assert_eq!(result, Err(Error::WorkLimit));
    assert_eq!(used, Some(160));
    assert_eq!(positions(&arena), before);
    assert_eq!(arena.edge_labels, edges);
    arena.source_place_labels(view, Cancellation::None).unwrap();
    assert_ne!(positions(&arena), before);
}

#[test]
fn source_place_labels_restores_mutated_positions_on_cancel_and_panic() {
    const SOURCE_POST_MUTATION_POLL: usize = 45;
    for panic_on_cancel in [false, true] {
        let mut arena = atomicity_fixture();
        let view = arena.root();
        let before = positions(&arena);
        let edges = arena.edge_labels.clone();
        let polls = Cell::new(0);
        let cancel = || {
            let poll = polls.get() + 1;
            polls.set(poll);
            if poll == SOURCE_POST_MUTATION_POLL {
                assert!(!panic_on_cancel, "label placement test panic");
                return Some(CancelReason::Cancelled);
            }
            None
        };

        let result = catch_unwind(AssertUnwindSafe(|| {
            arena.source_place_labels(view, Cancellation::Poll(&cancel))
        }));

        if panic_on_cancel {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap(), Err(Error::Cancelled));
        }
        assert_eq!(polls.get(), SOURCE_POST_MUTATION_POLL);
        assert_eq!(positions(&arena), before);
        assert_eq!(arena.edge_labels, edges);
    }
}

#[test]
fn source_place_labels_reserves_fixed_captions_in_either_declaration_order() {
    for reverse in [false, true] {
        let input = Graph {
            direction: None,
            nodes: vec![
                node("lead".to_owned(), 80.0, 80.0),
                node("department".to_owned(), 110.0, 60.0),
            ],
            edges: vec![],
        };
        let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input).unwrap());
        let view = arena.root();
        arena.containers_mut(view).clear();
        arena.node_state[0].source_shape = Some(D2ShapeKind::Person);
        arena.node_state[0].top_left = Some(Point { x: 15.0, y: 0.0 });
        arena.node_state[1].top_left = Some(Point { x: 0.0, y: 115.0 });
        for (slot, (text, width)) in [("Lead designer", 99.0), ("Engineering", 85.0)]
            .into_iter()
            .enumerate()
        {
            arena.ordered_graph.nodes[slot].label = Some(Label {
                text: text.to_owned(),
                width,
                height: 21.0,
            });
        }
        arena.set_decoration_positions(0, Some(11), None);
        arena.set_decoration_positions(1, Some(2), None);
        arena.ordered_graph.nodes[1]
            .packing_decoration
            .label_position_fixed = true;
        if reverse {
            arena.view_mut(view).nodes.reverse();
        }

        arena.source_place_labels(view, Cancellation::None).unwrap();

        assert_eq!(arena.label_position(0), Some(2));
        assert_eq!(arena.label_position(1), Some(2));
        assert!(
            arena.ordered_graph.nodes[1]
                .packing_decoration
                .label_position_fixed
        );
    }
}
