// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::layout_graph::{Label, source_views::EdgeLabelState};
use crate::route_output::Anchor;
use crate::{Edge, Node};

fn measured(edges: usize, reverse: bool) -> Graph {
    let node = |id: &str| Node {
        id: id.to_owned(),
        parent_id: None,
        direction: None,
        is_group: false,
        shape: "rect".to_owned(),
        width: 100.0,
        height: 60.0,
        label: String::new(),
        label_width: 0.0,
        label_height: 0.0,
    };
    Graph {
        direction: None,
        nodes: vec![node("a"), node("b")],
        edges: (0..edges)
            .map(|index| Edge {
                id: format!("e{index}"),
                source: "a".to_owned(),
                target: "b".to_owned(),
                source_arrow: reverse,
                target_arrow: !reverse,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    }
}

fn workspace(input: &Graph) -> (LayoutGraph, GraphArena) {
    let translated = LayoutGraph::translate(input).unwrap();
    let mut arena = GraphArena::from_layout_graph(translated.clone());
    arena.node_state[0].top_left = Some(Point { x: 10.0, y: 20.0 });
    arena.node_state[1].top_left = Some(Point { x: 250.0, y: 20.0 });
    for slot in 0..input.edges.len() {
        arena.edge_routes.insert(
            slot,
            vec![Point { x: 110.0, y: 50.0 }, Point { x: 250.0, y: 50.0 }],
        );
    }
    (translated, arena)
}

#[test]
fn source_edge_patch_preserves_authored_reverse_arrow_semantics() {
    let input = measured(1, true);
    let (translated, mut arena) = workspace(&input);
    let a = Point { x: 10.0, y: 20.0 };
    let b = Point { x: 30.0, y: 40.0 };
    arena.edge_routes.insert(0, vec![a, b]);
    arena.ordered_graph.edges[0].is_curve = true;
    arena.ordered_graph.edges[0].label = Some(Label {
        text: "caption".to_owned(),
        width: 80.0,
        height: 20.0,
    });
    arena.edge_labels.insert(
        0,
        EdgeLabelState {
            anchor: Some(Anchor::OutsideTopLeft),
            percentage: 0.25,
            fixed: true,
        },
    );

    let mut layout = SourceLayoutBindings::new(&input, &translated)
        .unwrap()
        .project(&arena, arena.root(), &HashSet::new(), Cancellation::None)
        .unwrap();

    let edge = &mut layout.edges[0];
    assert_eq!(edge.geometry.points, [b, a]);
    assert!(edge.is_curve);
    assert_eq!(
        edge.caption,
        Some(SourceEdgeCaption {
            anchor: Anchor::OutsideBottomRight,
            percentage: 0.75,
            size: [80, 20],
        }),
    );
    assert!(edge.geometry.label.is_some());
    edge.geometry.points[0].y += 17.0;
    assert_eq!(arena.edge_routes[&0], [a, b]);
    assert!(input.edges[0].source_arrow);
    assert!(!input.edges[0].target_arrow);
}

#[test]
fn source_edge_patch_drops_only_redundant_polyline_points() {
    let a = Point { x: 10.0, y: 20.0 };
    let b = Point { x: 10.0, y: 40.0 };
    let c = Point { x: 50.0, y: 40.0 };
    for (reverse, curve, raw, expected) in [
        (false, false, vec![a, a, b, b, c, c], Some(vec![a, b, c])),
        (true, false, vec![a, a, b, b, c, c], Some(vec![c, b, a])),
        (true, true, vec![a, b, b, c], Some(vec![c, b, b, a])),
        (false, false, vec![a, a], None),
    ] {
        let input = measured(1, reverse);
        let (translated, mut arena) = workspace(&input);
        arena.edge_routes.insert(0, raw.clone());
        arena.ordered_graph.edges[0].is_curve = curve;

        let actual = SourceLayoutBindings::new(&input, &translated)
            .unwrap()
            .project(&arena, arena.root(), &HashSet::new(), Cancellation::None);

        if let Some(expected) = expected {
            let edge = &actual.unwrap().edges[0];
            assert_eq!(edge.geometry.points, expected);
            assert_eq!(edge.is_curve, curve);
        } else {
            assert_eq!(actual.unwrap_err(), Error::InvalidGraph);
        }
        assert_eq!(arena.edge_routes[&0], raw);
        assert_eq!(input.edges[0].source_arrow, reverse);
        assert_ne!(input.edges[0].target_arrow, reverse);
    }
}

#[test]
fn source_layout_patch_removes_only_consumed_sequence_edges() {
    let input = measured(3, false);
    let (translated, mut arena) = workspace(&input);
    let bindings = SourceLayoutBindings::new(&input, &translated).unwrap();
    let root = arena.root();
    arena.view_mut(root).nodes.reverse();
    arena.view_mut(root).edges.reverse();
    let consumed = HashSet::from([translated.edges[1].id]);

    let layout = bindings
        .project(&arena, root, &consumed, Cancellation::None)
        .unwrap();
    let geometry = layout.into_geometry();
    assert_eq!(
        geometry
            .nodes
            .iter()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(
        geometry
            .edges
            .iter()
            .map(|edge| edge.id.as_str())
            .collect::<Vec<_>>(),
        ["e0", "e2"]
    );
    assert_eq!(arena.view(root).edges, [2, 1, 0]);

    arena.view_mut(root).edges = vec![2, 0];
    assert_eq!(
        bindings
            .project(&arena, root, &HashSet::new(), Cancellation::None)
            .unwrap_err(),
        Error::InvalidGraph,
    );
}

#[test]
fn source_layout_patch_failure_leaves_both_graphs_unchanged() {
    let input = measured(1, false);
    let (translated, mut arena) = workspace(&input);
    let root = arena.root();
    let bindings = SourceLayoutBindings::new(&input, &translated).unwrap();
    arena.ordered_graph.nodes[1].id += 1;
    let positions = [arena.node_state[0].top_left, arena.node_state[1].top_left];
    let routes = arena.edge_routes.clone();

    let result = bindings.project(&arena, root, &HashSet::new(), Cancellation::None);

    assert_eq!(result.unwrap_err(), Error::InvalidGraph);
    assert_eq!(
        [arena.node_state[0].top_left, arena.node_state[1].top_left],
        positions
    );
    assert_eq!(arena.edge_routes, routes);
    assert_eq!(input.nodes[0].width, 100.0);
    assert_eq!(input.nodes[1].id, "b");
    assert_eq!(input.edges[0].id, "e0");
}
