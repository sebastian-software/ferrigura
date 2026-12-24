// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction_marks_test.go.

use super::super::PlacementTransactionOptions;
use super::*;
use crate::fast_hash::FastHashSet;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS};

struct Record {
    parent: Option<usize>,
    position: Point,
    size: [f64; 2],
    active: bool,
    container: bool,
}

fn draw(rng: &mut GoRand, bound: usize) -> f64 {
    f64::from(u32::try_from(rng.int31n(bound)).unwrap())
}

pub(in crate::layout_graph::source_views::snapshot::placement_transaction) fn random_container_graph(
    rng: &mut GoRand,
) -> GraphArena {
    let count = 4 + rng.int31n(40);
    let mut containers = Vec::new();
    let records = (0..count)
        .map(|node| {
            let size = [20.0 + draw(rng, 200), 20.0 + draw(rng, 200)];
            let position = Point {
                x: draw(rng, 1500),
                y: draw(rng, 1500),
            };
            let parent = (!containers.is_empty() && rng.int31n(3) != 0)
                .then(|| containers[rng.int31n(containers.len())]);
            let active = rng.int31n(6) != 0;
            let container = rng.int31n(3) == 0;
            if container {
                containers.push(node);
            }
            Record {
                parent,
                position,
                size,
                active,
                container,
            }
        })
        .collect::<Vec<_>>();
    let mut edges = Vec::new();
    let mut padding = Vec::new();
    for _ in 0..count {
        let from = rng.int31n(count);
        let to = rng.int31n(count);
        if from != to {
            edges.push([from, to]);
            padding.push([draw(rng, 120), draw(rng, 120)]);
        }
    }

    let mut graph = arena(count, &edges);
    let root = graph.root();
    graph.containers_mut(root).clear();
    graph.view_mut(root).nodes.clear();
    for (node, record) in records.into_iter().enumerate() {
        let ordered_node = &mut graph.ordered_graph.nodes[node];
        ordered_node.parent = record.parent;
        [ordered_node.width, ordered_node.height] = record.size;
        let state = &mut graph.node_state[node];
        state.top_left = Some(record.position);
        state.is_container |= record.container;
        if rng.int31n(5) == 0 {
            let top = draw(rng, 40);
            let left = draw(rng, 40);
            state.margin = [left, top, 0.0, 0.0];
        }
        if let Some(parent) = record.parent {
            graph.node_state[parent].is_container = true;
        }
        graph
            .containers_mut(root)
            .entry(record.parent)
            .or_default()
            .push(node);
        if record.active {
            graph.view_mut(root).nodes.push(node);
        }
    }
    for (edge, [width, height]) in graph.ordered_graph.edges.iter_mut().zip(padding) {
        edge.min_width = width;
        edge.min_height = height;
    }
    graph
}

fn graph_overlap_check(
    graph: &GraphArena,
    transaction: &PlacementTransaction,
    node: usize,
    area: Box,
    work: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    let (mut exceptions, units) = graph.descendants(transaction.view, Some(node), true);
    charge(work, units)?;
    finish(work)?;
    if graph.ordered_graph.nodes[node].parent.is_some() {
        exceptions.extend(ancestors(graph, node, work)?);
    }
    let mut pairs = FastHashSet::default();
    transaction.extend_existing_near(node, &mut pairs);
    graph.overlaps_with_dimensions(
        transaction.view,
        node,
        area,
        &exceptions,
        |other| pairs.contains(&other),
        work,
    )
}

#[test]
fn source_container_overlap_checks_match_graph_checks_after_snapshot_replacement() {
    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    let mut checks = 0;
    let mut bad = 0;
    for seed in 0..300 {
        let mut rng = GoRand::new(seed);
        let mut graph = random_container_graph(&mut rng);
        let root = graph.root();
        let options = PlacementTransactionOptions {
            affect_containers: true,
            ..Default::default()
        };
        let mut setup =
            WorkGuard::new(cancellation, "ContainerCheckTest", MAX_ENGINE_WORK_UNITS).unwrap();
        let transaction = graph
            .begin_placement_transaction(root, options, &mut setup)
            .unwrap();
        if rng.int31n(2) == 0 {
            let _other = graph
                .begin_placement_transaction(root, options, &mut setup)
                .unwrap();
        }
        for node in graph.view(root).nodes.clone() {
            if rng.int31n(4) == 0 {
                graph.node_state[node].top_left.as_mut().unwrap().x += draw(&mut rng, 200) - 100.0;
            }
        }
        for &node in graph.containers(root).keys().flatten() {
            let area = graph.node_box(node).unwrap().unwrap();
            let make_guard = || {
                WorkGuard::new(cancellation, "ContainerCheckRun", MAX_ENGINE_WORK_UNITS).unwrap()
            };
            let mut stepped = make_guard();
            let expected = graph_overlap_check(&graph, &transaction, node, area, &mut stepped);
            let mut optimized = make_guard();
            let actual = transaction.container_overlap_bad(&graph, node, area, &mut optimized);
            assert_eq!(actual, expected, "seed {seed}, node {node}");
            assert_eq!(optimized.used(), stepped.used(), "seed {seed}, node {node}");
            checks += 1;
            let overlaps = actual.unwrap();
            bad += usize::from(overlaps);
            println!(
                "FERRIGURA_CONTAINER_OVERLAP {seed} {} {overlaps} {}",
                graph.ordered_graph.nodes[node].id,
                optimized.used()
            );
        }
    }
    assert!(checks > 0 && bad > 0);
}
