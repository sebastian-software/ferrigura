// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/{binpack_aspect_ratio,binpack_correctness}_test.go.

use super::{GraphArena, SourceStartup, decode};
use crate::{
    Point,
    geometry::Box,
    layout_graph::bounds::{bounding_box_values, fixed_bounding_box_values},
    limits::Cancellation,
    node_shape::D2ShapeKind,
    ovg_seed::flat_search::{Rectangle, trace_d2_shape_border},
    source_engine::{
        pipeline::{Stage, Workspace, stage_plan},
        transaction_work,
    },
};

fn node_by_id(arena: &GraphArena, id: i64) -> usize {
    arena
        .view(arena.root())
        .nodes
        .iter()
        .copied()
        .find(|&slot| arena.ordered_graph.nodes[slot].id == id)
        .unwrap()
}

fn body(arena: &GraphArena, slot: usize) -> Box {
    let node = &arena.ordered_graph.nodes[slot];
    let Point { x, y } = arena.node_state[slot].top_left.unwrap();
    Box {
        x,
        y,
        width: node.width,
        height: node.height,
    }
}

#[test]
fn source_routed_bin_pack_preserves_circle_aspect_ratio() {
    let input = decode(include_bytes!("packing/routed-circle.json"));
    let mut pipeline = SourceStartup::new(input, 11);
    let mut transactions = transaction_work(Cancellation::None).unwrap();
    let mut packed = false;
    pipeline.reset_clusters();
    pipeline.reset_full_layout_route_state();
    for &stage in stage_plan(None) {
        if stage == Stage::BinPack && packed {
            let arena = &pipeline.arena;
            let circle = node_by_id(arena, 4);
            assert!(arena.node_state[circle].is_container);
            assert_eq!(arena.source_shape_kind(circle), D2ShapeKind::Circle);
            let edges = &arena.ordered_graph.nodes[circle].incident_edges;
            assert!(!edges.is_empty());
            assert!(edges.iter().all(|edge| arena.edge_routes[edge].len() >= 2));
            pipeline.run_stage(stage, &mut transactions).unwrap();
            let square = body(&pipeline.arena, circle);
            assert_eq!(square.width, square.height);
            return;
        }
        pipeline.run_stage(stage, &mut transactions).unwrap();
        let arena = &pipeline.arena;
        let circle = node_by_id(arena, 4);
        if arena.source_shape_kind(circle).aspect_ratio_one() {
            let square = body(arena, circle);
            assert_eq!(square.width, square.height, "{stage:?}");
        }
        packed |= stage == Stage::BinPack;
    }
    panic!("No routed BinPack stage");
}

#[test]
fn source_autolayout_keeps_the_route_on_the_final_oval_border() {
    let input = decode(include_bytes!("packing/oval-route.json"));
    let result = SourceStartup::run_seed(&input, 1, None, Cancellation::None, false)
        .unwrap()
        .arena;
    let oval = node_by_id(&result, 1);
    let external = node_by_id(&result, 100);
    let edge = result
        .view(result.root())
        .edges
        .iter()
        .copied()
        .find(|&slot| {
            let edge = &result.ordered_graph.edges[slot];
            edge.from == oval && edge.to == external
        })
        .unwrap();
    let endpoint = result.edge_routes[&edge][0];
    let Box {
        x,
        y,
        width,
        height,
    } = body(&result, oval);
    let expected = trace_d2_shape_border(
        result.source_shape_kind(oval),
        Rectangle {
            x,
            y,
            width,
            height,
        },
        endpoint,
        Point {
            x: x + width / 2.0,
            y: y + height / 2.0,
        },
    );
    assert!((endpoint.x - expected.x).hypot(endpoint.y - expected.y) <= 2.0);
}

#[test]
fn source_bin_pack_keeps_children_inside_asymmetric_containers() {
    let fixtures = [
        (
            include_bytes!("packing/step.json").as_slice(),
            290002619799509563,
            1,
        ),
        (include_bytes!("packing/diamond.json").as_slice(), 46, 4),
    ];
    for (input, seed, id) in fixtures {
        let input = decode(input);
        let arena = SourceStartup::run_seed(&input, seed, None, Cancellation::None, false)
            .unwrap()
            .arena;
        assert_container_padding(&arena);
        let container = node_by_id(&arena, id);
        let inner = arena
            .source_shape_kind(container)
            .rounded_inner_box(body(&arena, container));
        for &child in &arena.containers(arena.root())[&Some(container)] {
            let child_box = body(&arena, child);
            assert!(
                inner.x <= child_box.x
                    && inner.y <= child_box.y
                    && inner.right() >= child_box.right()
                    && inner.bottom() >= child_box.bottom(),
                "{id}: child {} escapes {inner:?}: {child_box:?}",
                arena.ordered_graph.nodes[child].id,
            );
        }
    }
}

fn assert_container_padding(arena: &GraphArena) {
    for (&container, children) in arena.containers(arena.root()) {
        let Some(container) = container else { continue };
        let (children_tl, children_br) =
            fixed_bounding_box_values(children, |slot| arena.bounds_node(slot)).unwrap();
        let (tl, br) = bounding_box_values(&[container], |slot| arena.bounds_node(slot)).unwrap();
        let Box { width, height, .. } = body(arena, container);
        let shape = arena.source_shape_kind(container);
        let overflow = [
            (children_tl.x - tl.x).abs() > width / 2.0,
            (children_br.x - br.x).abs() > width / 2.0,
            (children_tl.y - tl.y).abs() > height / 2.0,
            (children_br.y - br.y).abs() > height / 2.0
                && !matches!(shape, D2ShapeKind::Person | D2ShapeKind::Document),
        ]
        .into_iter()
        .filter(|&side| side)
        .count();
        let allowed = if shape == D2ShapeKind::Cloud {
            1
        } else if shape.aspect_ratio_one() {
            2
        } else {
            0
        };
        assert!(
            overflow <= allowed,
            "container {} has {overflow} sides with excess padding",
            arena.ordered_graph.nodes[container].id
        );
    }
}
