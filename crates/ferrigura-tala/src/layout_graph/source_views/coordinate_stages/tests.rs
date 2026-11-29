// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Point;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};

#[test]
fn source_rescale_updates_the_cell_and_all_active_positions_only() {
    let input: TreePreprocessInput = serde_json::from_value(serde_json::json!({
        "nodes": [
            {"id":1,"parent":null,"fixed":true,"topLeft":{"x":-0.75,"y":22.5},
             "width":45.0,"height":30.25,"table":false,"isContainer":true,
             "forceHierarchy":false,"nears":[],"active":true,"ownsGraph":true},
            {"id":2,"parent":1,"fixed":false,"topLeft":{"x":0.5,"y":30.0},
             "width":51.5,"height":80.75,"table":false,"isContainer":false,
             "forceHierarchy":false,"nears":[],"active":true,"ownsGraph":false},
            {"id":3,"parent":1,"fixed":false,"topLeft":{"x":0.25,"y":30.5},
             "width":20000.0,"height":0.25,"table":false,"isContainer":false,
             "forceHierarchy":false,"nears":[],"active":false,"ownsGraph":true}
        ],
        "edges":[{"id":20,"from":1,"to":2,"arrows":["none","none"],
          "route":[{"x":3.25,"y":5.75},{"x":40.0,"y":50.0}]}],
        "containers":[[null,[1]],[1,[2,3]]],
        "sequences":[],"rootHierarchy":false,"extractOnly":false,
    }))
    .unwrap();
    let mut arena = source_fixture(&input).unwrap();
    let view = arena.root();
    let route = arena.edge_routes[&0].clone();
    arena.view_mut(view).cell_size = 20.0;
    arena.view_mut(view).edge_length_cache.insert(11, 37.0);

    arena.source_rescale(view);

    assert_eq!(arena.view(view).cell_size, 81.0);
    assert_eq!(arena.view(view).nodes, [0, 1]);
    assert_eq!(arena.view(view).edges, [0]);
    assert_eq!(arena.view(view).edge_length_cache.get(&11), Some(&37.0));
    let [first, second, inactive] = &arena.node_state[..] else {
        panic!("expected three source records");
    };
    assert_eq!(
        first.top_left,
        Some(Point {
            x: 999.25,
            y: 1022.5
        })
    );
    assert_eq!(
        second.top_left,
        Some(Point {
            x: 1000.5,
            y: 1030.0
        })
    );
    assert_eq!(inactive.top_left, Some(Point { x: 0.25, y: 30.5 }));
    assert_eq!(arena.edge_routes[&0], route);
    assert_eq!(
        arena.ordered_graph.nodes[0].fixed_top_left,
        Some(Point { x: 0.0, y: 0.0 }),
    );
}

fn normalize_fixture(fixed: bool) -> GraphArena {
    use crate::layout_graph::{Label, source_views::EdgeLabelState};
    use crate::route_output::Anchor;

    let input: TreePreprocessInput = serde_json::from_value(serde_json::json!({
        "nodes": [
            {"id":1,"parent":null,"fixed":fixed,"topLeft":{"x":83.125,"y":911.375},
             "width":45.0,"height":30.25,"table":false,"isContainer":false,
             "forceHierarchy":false,"nears":[],"active":true,"ownsGraph":true},
            {"id":2,"parent":null,"fixed":false,"topLeft":{"x":930.125,"y":152.875},
             "width":51.5,"height":80.75,"table":false,"isContainer":false,
             "forceHierarchy":false,"nears":[],"active":true,"ownsGraph":true}
        ],
        "edges":[{"id":20,"from":1,"to":2,"arrows":["none","none"],
          "route":[{"x":-2.75,"y":20.5},{"x":50.25,"y":20.5}]}],
        "containers":[[null,[1,2]]],
        "sequences":[],"rootHierarchy":false,"extractOnly":false,
    }))
    .unwrap();
    let mut arena = source_fixture(&input).unwrap();
    arena.ordered_graph.edges[0].label = Some(Label {
        text: "large caption".to_owned(),
        width: 110.0,
        height: 41.0,
    });
    arena.edge_labels.insert(
        0,
        EdgeLabelState {
            anchor: Some(Anchor::InsideMiddleCenter),
            percentage: 0.75,
            fixed: true,
        },
    );
    arena
}

#[test]
fn source_normalize_uses_the_routed_caption_for_unpinned_origin() {
    let mut arena = normalize_fixture(false);
    let view = arena.root();
    let label = arena.edge_labels[&0];
    arena.view_mut(view).cell_size = 60.0;

    arena.source_normalize(view).unwrap();

    assert_eq!(arena.view(view).cell_size, 60.0);
    assert_eq!(arena.edge_labels[&0], label);
    assert_eq!(
        arena.node_state[0].top_left,
        Some(Point {
            x: 114.125,
            y: 911.375
        })
    );
    assert_eq!(
        arena.edge_routes[&0],
        [Point { x: 28.25, y: 20.5 }, Point { x: 81.25, y: 20.5 }]
    );
}

#[test]
fn source_normalize_removes_only_rescale_padding_when_fixed() {
    let mut arena = normalize_fixture(true);
    let view = arena.root();
    let fixed = arena.ordered_graph.nodes[0].fixed_top_left;
    // The fixed-origin branch does not inspect the caption.
    arena.edge_labels.remove(&0).unwrap();

    arena.source_normalize(view).unwrap();

    assert_eq!(arena.ordered_graph.nodes[0].fixed_top_left, fixed);
    assert_eq!(
        arena.node_state[0].top_left,
        Some(Point {
            x: -916.875,
            y: -88.625
        })
    );
    assert_eq!(
        arena.edge_routes[&0][0],
        Point {
            x: -1002.75,
            y: -979.5
        }
    );
    assert!(!arena.edge_labels.contains_key(&0));
}
