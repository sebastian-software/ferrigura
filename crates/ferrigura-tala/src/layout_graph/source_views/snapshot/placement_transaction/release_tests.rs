// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{container_memo,existing_overlaps}_test.go.

use super::containers::random_container_graph;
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
            geometry_record(body.id, point, body.width, body.height)
        })
        .collect()
}

fn geometry_record(id: i64, point: Point, width: f64, height: f64) -> [String; 5] {
    let [x, y, width, height] =
        [point.x, point.y, width, height].map(|value| format!("{:016x}", value.to_bits()));
    [id.to_string(), x, y, width, height]
}

#[derive(Debug, PartialEq)]
struct Relations {
    near: Vec<[i64; 2]>,
    exact: Vec<[i64; 2]>,
    near_keys: usize,
    near_references: usize,
}

fn relations(graph: &GraphArena, overlaps: &ExistingOverlaps) -> Relations {
    let ordered_pairs = |rows: &[Vec<usize>]| {
        let mut pairs = Vec::new();
        for (slot, row) in rows.iter().enumerate().take(overlaps.nodes.len()) {
            let id = graph.ordered_graph.nodes[overlaps.nodes[slot]].id;
            for &target in row {
                let other = graph.ordered_graph.nodes[overlaps.nodes[target]].id;
                if id < other {
                    pairs.push([id, other]);
                }
            }
        }
        pairs.sort_unstable();
        pairs
    };
    let near_rows = &overlaps.near[..overlaps.nodes.len()];
    Relations {
        near: ordered_pairs(near_rows),
        exact: ordered_pairs(&overlaps.exact),
        near_keys: near_rows.iter().filter(|row| !row.is_empty()).count(),
        near_references: near_rows.iter().map(Vec::len).sum(),
    }
}

#[test]
fn source_released_transaction_reuses_snapshot_and_overlap_storage() {
    let signal = || None;
    let create_guard = || {
        WorkGuard::new(
            Cancellation::Signal(&signal),
            "ReleaseTest",
            MAX_ENGINE_WORK_UNITS,
        )
        .unwrap()
    };
    let options = PlacementTransactionOptions {
        affect_containers: true,
        ..Default::default()
    };
    for seed in 0..150 {
        let mut rng = GoRand::new(seed);
        let mut graph = random_container_graph(&mut rng);
        let view = graph.root();
        let mut order_backing = None;
        for round in 0..4 {
            let order = graph.view(view).nodes.clone();
            for &node in &order {
                if rng.int31n(3) == 0 {
                    graph.node_state[node].top_left.as_mut().unwrap().x +=
                        draw(&mut rng, 120) - 60.0;
                }
            }
            let mut fresh = PlacementFrame::default();
            let mut fresh_work = create_guard();
            capture_placement(&graph, view, false, &mut fresh, &mut fresh_work).unwrap();
            let fresh_overlaps =
                ExistingOverlaps::capture(&graph, view, &mut fresh_work, MAX_OVERLAP_REFERENCES)
                    .unwrap();

            let mut reused_work = create_guard();
            let transaction = graph
                .begin_placement_transaction_with_guard(view, options, &mut reused_work)
                .unwrap();
            assert_eq!(reused_work.used(), fresh_work.used(), "{seed}/{round}");
            assert_eq!(transaction.geometry.stored_nodes(), fresh.stored_nodes());
            for &(slot, expected) in fresh.stored_node_geometry() {
                assert_eq!(transaction.geometry.body(&graph, slot), Some(expected));
            }
            assert_eq!(transaction.geometry.order, fresh.order);
            if let Some(backing) = order_backing {
                assert_eq!(transaction.geometry.order.as_ptr(), backing);
            }
            order_backing = Some(transaction.geometry.order.as_ptr());
            let actual = relations(&graph, &transaction.existing);
            assert_eq!(actual, relations(&graph, &fresh_overlaps), "{seed}/{round}");

            let active = node_geometry(&graph, &transaction.geometry.order);
            let mut stored = transaction
                .geometry
                .stored_node_geometry()
                .iter()
                .map(|&(slot, body)| {
                    geometry_record(
                        graph.ordered_graph.nodes[slot].id,
                        body.origin.unwrap(),
                        body.width,
                        body.height,
                    )
                })
                .collect::<Vec<_>>();
            stored.sort_unstable();
            println!(
                "TALA_SOURCE_TRANSACTION_RELEASE {}",
                serde_json::json!([
                    "transaction",
                    seed,
                    round,
                    reused_work.used(),
                    active,
                    stored,
                    actual.near,
                    actual.exact,
                    actual.near_keys,
                    actual.near_references,
                ])
            );
            transaction.rollback(&mut graph);
            assert_eq!(node_geometry(&graph, &graph.view(view).nodes), active);
            drop(transaction);
            graph.view(view).placement_storage.inspect(|spare| {
                assert_eq!(spare.geometry.len(), 1);
                assert_eq!(spare.overlaps.len(), 1);
                assert!(spare.overlaps[0].nodes.is_empty());
                assert!(spare.overlaps[0].index.is_empty());
                assert!(
                    spare.overlaps[0]
                        .near
                        .iter()
                        .chain(&spare.overlaps[0].exact)
                        .all(Vec::is_empty)
                );
            });
        }
    }
}
