// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/layout_invariants_test.go.

use super::*;
use crate::layout_graph::LayoutGraph;
use crate::{Graph, Node, Point};

fn arena(count: u32) -> GraphArena {
    let graph = Graph {
        direction: None,
        nodes: (1..=count)
            .map(|id| Node {
                id: id.to_string(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rect".into(),
                width: 10.0,
                height: 10.0,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: Vec::new(),
    };
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&graph).unwrap());
    for (record, id) in arena.ordered_graph.nodes.iter_mut().zip(1..=count) {
        record.id = i64::from(id);
    }
    arena
}

fn check(name: &str, result: Result<(), Violation>, accepted: bool) {
    assert_eq!(result.is_ok(), accepted, "{name}");
    let reason = result.map_or_else(
        |error| {
            let classified: &dyn std::error::Error = &error;
            assert!(classified.is::<Violation>());
            classified.to_string()
        },
        |()| "accepted".into(),
    );
    println!("FERRIGURA_INVARIANT {name} {reason}");
}

#[test]
fn source_placement_validation_identifies_the_unplaced_child() {
    let mut graph = arena(3);
    let view = graph.root();
    graph.ordered_graph.nodes[0].width = 100.0;
    graph.ordered_graph.nodes[0].height = 100.0;
    graph.node_state[1].top_left = Some(Point { x: 0.0, y: 0.0 });
    graph.node_state[2].top_left = None;
    graph.view_mut(view).nodes = vec![1];
    check("placed", validate_placed_nodes(&graph, view, Some(0)), true);
    graph.view_mut(view).nodes.push(2);
    check(
        "unplaced",
        validate_placed_nodes(&graph, view, Some(0)),
        false,
    );
}

#[test]
fn source_placement_validation_reports_grid_spacing_and_allows_fixed_coordinates() {
    let mut graph = arena(1);
    let view = graph.root();
    graph.view_mut(view).cell_size = 10.0;
    graph.node_state[0].top_left = Some(Point { x: 20.0, y: 30.0 });
    check("grid", validate_grid_alignment(&graph, view), true);
    graph.node_state[0].top_left.as_mut().unwrap().x = 21.0;
    check("offset", validate_grid_alignment(&graph, view), false);
    graph.node_state[0].top_left.as_mut().unwrap().x = 20.5;
    check("fractional", validate_grid_alignment(&graph, view), false);
    graph.ordered_graph.nodes[0].fixed_top_left = graph.node_state[0].top_left;
    check("fixed", validate_grid_alignment(&graph, view), true);
    graph.view_mut(view).cell_size = 0.0;
    check("zero-cell", validate_grid_alignment(&graph, view), false);
    graph.view_mut(view).cell_size = 10.5;
    check(
        "fractional-cell",
        validate_grid_alignment(&graph, view),
        false,
    );
}
