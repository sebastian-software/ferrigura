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
