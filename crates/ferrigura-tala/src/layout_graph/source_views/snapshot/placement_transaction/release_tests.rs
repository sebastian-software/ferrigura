// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{container_memo,existing_overlaps}_test.go.

use super::*;
use crate::Point;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS};

struct Body {
    parent: Option<usize>,
    point: Point,
    size: [f64; 2],
}

fn draw(rng: &mut GoRand, count: usize) -> f64 {
    f64::from(u32::try_from(rng.int31n(count)).unwrap())
}

fn spread_fixture() -> GraphArena {
    let mut rng = GoRand::new(3);
    let groups = 2 + rng.int31n(4);
    let mut bodies = Vec::new();
    let mut containers = Vec::new();
    let mut add = |rng: &mut GoRand, parent, x, y| {
        let slot = bodies.len();
        let size = [30.0 + draw(rng, 40), 30.0 + draw(rng, 40)];
        bodies.push(Body {
            parent,
            point: Point { x, y },
            size,
        });
        slot
    };
    for group in 0..groups {
        let x = f64::from(u32::try_from(group * (400 + rng.int31n(500))).unwrap())
            + 0.5 * draw(&mut rng, 2);
        let y = draw(&mut rng, 300);
        let frame = add(&mut rng, None, x, y);
        containers.push(frame);
        if rng.int31n(2) == 0 {
            let inner = add(&mut rng, Some(frame), x + 40.0, y + 200.0);
            containers.push(inner);
            let mut child = 0;
            while child < 1 + rng.int31n(2) {
                let dx = f64::from(u32::try_from(child * 120).unwrap());
                add(&mut rng, Some(inner), x + 60.0 + dx, y + 220.0);
                child += 1;
            }
        }
        let mut child = 0;
        while child < 2 + rng.int31n(3) {
            let dx = f64::from(u32::try_from(child * 120).unwrap());
            add(&mut rng, Some(frame), x + 40.0 + dx, y + 40.0);
            child += 1;
        }
    }
    let mut extra = 0;
    while extra < 1 + rng.int31n(3) {
        let x = draw(&mut rng, groups * 700);
        let y = 900.0 + draw(&mut rng, 300);
        add(&mut rng, None, x, y);
        extra += 1;
    }
    let mut edges = Vec::new();
    for _ in 0..bodies.len() {
        let from = rng.int31n(bodies.len());
        let to = rng.int31n(bodies.len());
        if from != to && rng.int31n(2) == 0 {
            edges.push([from, to]);
        }
    }
    let mut graph = arena(bodies.len(), &edges);
    let view = graph.root();
    graph.containers_mut(view).clear();
    for (slot, body) in bodies.into_iter().enumerate() {
        let record = &mut graph.ordered_graph.nodes[slot];
        record.parent = body.parent;
        [record.width, record.height] = body.size;
        graph.node_state[slot].source_shape_is_unset = true;
        graph.node_state[slot].top_left = Some(body.point);
        graph
            .containers_mut(view)
            .entry(body.parent)
            .or_default()
            .push(slot);
        if let Some(parent) = body.parent {
            graph.ordered_graph.nodes[parent].children.push(slot);
        }
    }
    for &container in containers.iter().rev() {
        graph.node_state[container].is_container = true;
    }
    for &container in containers.iter().rev() {
        graph.wrap_container_children(container).unwrap();
    }
    for edge in &mut graph.ordered_graph.edges {
        edge.target_arrow = false;
        edge.min_width = 0.0;
        edge.min_height = 0.0;
    }
    graph
}

#[test]
fn source_released_geometry_clone_keeps_the_source_overlap_set() {
    let mut graph = spread_fixture();
    let view = graph.root();
    let signal = || None;
    let mut work = WorkGuard::new(
        Cancellation::Signal(&signal),
        "Transaction",
        MAX_ENGINE_WORK_UNITS,
    )
    .unwrap();
    let transaction = graph
        .begin_placement_transaction(
            view,
            PlacementTransactionOptions {
                affect_containers: true,
                ..Default::default()
            },
            &mut work,
        )
        .unwrap();
    let set = Arc::as_ptr(&transaction.existing);
    let source_frame = transaction.geometry.order.as_ptr();
    let mut clone = transaction.clone_geometry_context(&work).unwrap();
    clone.update_state(&mut graph, &mut work).unwrap();
    clone.update_state(&mut graph, &mut work).unwrap();
    assert_eq!(Arc::as_ptr(&clone.existing), set);
    assert_ne!(clone.geometry.order.as_ptr(), source_frame);
    let detached_frame = clone.geometry.order.as_ptr();
    let spare_frame = clone.spare_geometry.as_ref().unwrap().order.as_ptr();
    drop(clone);
    let [geometry_spares, overlap_spares] = graph.view(view).placement_storage.inspect(|spare| {
        assert!(
            spare
                .geometry
                .iter()
                .any(|frame| frame.order.as_ptr() == detached_frame)
        );
        assert!(
            spare
                .geometry
                .iter()
                .any(|frame| frame.order.as_ptr() == spare_frame)
        );
        assert!(
            spare
                .geometry
                .iter()
                .all(|frame| frame.order.as_ptr() != source_frame)
        );
        [spare.geometry.len(), spare.overlaps.len()]
    });
    assert_eq!([geometry_spares, overlap_spares], [2, 0]);
    let other = graph
        .begin_placement_transaction(view, PlacementTransactionOptions::default(), &mut work)
        .unwrap();
    assert_ne!(Arc::as_ptr(&other.existing), set);
    assert_eq!(Arc::as_ptr(&transaction.existing), set);
    assert!([detached_frame, spare_frame].contains(&other.geometry.order.as_ptr()));

    let geometry = node_geometry(&graph, &graph.view(view).nodes);
    println!(
        "TALA_SOURCE_TRANSACTION_RELEASE {}",
        serde_json::json!(["clone", geometry_spares, overlap_spares, geometry])
    );
}

fn node_geometry(arena: &GraphArena, order: &[usize]) -> Vec<[String; 5]> {
    order
        .iter()
        .map(|&slot| {
            let state = &arena.node_state[slot];
            let body = &arena.ordered_graph.nodes[slot];
            let point = state.top_left.unwrap();
            let [x, y, width, height] = [point.x, point.y, body.width, body.height]
                .map(|value| format!("{:016x}", value.to_bits()));
            [body.id.to_string(), x, y, width, height]
        })
        .collect()
}
