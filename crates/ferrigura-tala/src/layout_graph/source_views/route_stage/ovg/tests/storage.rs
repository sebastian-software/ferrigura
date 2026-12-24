// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_test,ovg_assertions_test}.go.

use std::sync::Arc;

use super::super::{
    connection_sweep::{LEFT, RIGHT},
    ports::SourceOvg,
};
use super::*;
use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::layout_graph::source_views::route_stage::tree_lane::TreeVisibility;
use crate::layout_graph::source_views::{GraphArena, HierarchyId, HierarchyView, tests::arena};

fn setup() -> (SourceOvgBuild<'static>, SourceRouteGuard<'static>) {
    let stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let work =
        SourceOvgBuild::without_stage(Cancellation::None, OvgBuildLimits::default()).unwrap();
    (work, stage)
}

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

#[test]
fn source_ovg_unchecked_insertion_keeps_both_point_slots() {
    let mut ovg = SourceOvg::new(Vec::new());
    let at = point(1.0, 1.0);
    let first = ovg.insert_vertex(at);
    let second = ovg.insert_vertex(at);
    assert_eq!(ovg.active, [first, second]);
    assert_ne!(first, second);
    assert_eq!(ovg.vertex_at(at), Some(second));
    println!("TALA_OVG_STORAGE unchecked {} {}", ovg.active.len(), second);
}

#[test]
fn source_ovg_merge_canonicalizes_base_and_hierarchy_ports() {
    let mut graph = arena(2, &[]);
    let root = graph.root();
    // Go AddNode does not register rows in Graph.Containers.
    graph.containers_mut(root).clear();
    for (slot, body) in graph.ordered_graph.nodes.iter_mut().enumerate() {
        body.width = 100.0;
        body.height = 100.0;
        graph.node_state[slot].top_left = Some(point((slot * 100) as f64, 0.0));
    }
    graph.hierarchy_records.push(HierarchyView {
        levels: FastHashMap::from_iter([(1, 0)]),
        level_count: 1,
    });
    graph.node_state[1].hierarchy = Some(HierarchyId(0));

    let (mut work, mut stage) = setup();
    let ovg = graph
        .build_source_ovg(root, &[], &mut work, &mut stage)
        .unwrap();
    let at = point(100.0, 50.0);
    let shared = ovg.vertex_at(at).unwrap();
    for (owner, direction) in [(0, RIGHT), (1, LEFT)] {
        assert!(
            ovg.vertices[shared]
                .owners
                .iter()
                .any(|port| port.node == owner && port.sides & direction != 0),
            "lost owner {owner} at {at:?}",
        );
    }
    let count_ports = |owner| {
        let mut count = 0;
        for &slot in ovg.ports(owner) {
            if ovg.point(slot) == at {
                assert_eq!(slot, shared);
                count += 1;
            }
        }
        assert!(count > 0);
        count
    };
    let mut adjacent = 0;
    for edge in &ovg.edges {
        for slot in edge.ends {
            if ovg.point(slot) == at {
                assert_eq!(slot, shared);
                adjacent += 1;
            }
        }
    }
    println!(
        "TALA_OVG_STORAGE merge {} {} {adjacent}",
        count_ports(0),
        count_ports(1)
    );
}

fn fixed_graph() -> GraphArena {
    let mut graph = arena(2, &[]);
    graph.node_state[1].top_left = graph.node_state[0].top_left;
    graph.ordered_graph.nodes[0].fixed_top_left = graph.node_state[0].top_left;
    graph
}

#[test]
fn source_ovg_fixed_overlaps_cache_keys_ordered_node_subsets() {
    let graph = fixed_graph();
    let root = graph.root();
    let ovg = SourceOvg::new(vec![0, 1]);
    let (mut work, mut stage) = setup();
    let subset = ovg
        .fixed_overlaps_for(&graph, root, &[0], &mut work, &mut stage)
        .unwrap();
    assert!(subset.is_empty());
    let first = work.usage()[3];
    let full = ovg
        .fixed_overlaps_for(&graph, root, &[0, 1], &mut work, &mut stage)
        .unwrap();
    assert_eq!(*full, std::collections::HashSet::from([0]));
    let second = work.usage()[3];
    let subset_again = ovg
        .fixed_overlaps_for(&graph, root, &[0], &mut work, &mut stage)
        .unwrap();
    assert!(subset_again.is_empty());
    assert!(Arc::ptr_eq(&subset, &subset_again));
    println!(
        "TALA_OVG_STORAGE cache {first} {second} {}",
        work.usage()[3]
    );
}

#[test]
fn source_ovg_fixed_overlap_cache_accepts_concurrent_subsets() {
    let graph = fixed_graph();
    let ovg = SourceOvg::new(vec![0, 1]);
    let all = [&[0][..], &[0, 1][..]];
    for trial in 0..4 {
        let barrier = std::sync::Barrier::new(40);
        std::thread::scope(|scope| {
            let mut results = Vec::new();
            for _ in 0..20 {
                for (expected, &subset) in all.iter().enumerate() {
                    let (graph, ovg, barrier) = (&graph, &ovg, &barrier);
                    results.push(scope.spawn(move || {
                        let (mut work, mut stage) = setup();
                        barrier.wait();
                        let overlap = ovg
                            .fixed_overlaps_for(graph, graph.root(), subset, &mut work, &mut stage)
                            .unwrap();
                        assert_eq!(overlap.len(), expected);
                        (expected, overlap)
                    }));
                }
            }
            let mut cached = [None, None];
            for result in results {
                let (expected, overlap) = result.join().unwrap();
                if let Some(first) = &cached[expected] {
                    assert!(Arc::ptr_eq(first, &overlap), "trial {trial}");
                } else {
                    cached[expected] = Some(overlap);
                }
            }
        });
    }
    assert_eq!(ovg.fixed_overlap_cache.lock().unwrap().len(), 2);
    println!("TALA_OVG_STORAGE concurrent 20 20");
}

#[test]
fn source_ovg_visibility_bounds_for_empty_and_populated_graph() {
    let (mut work, mut stage) = setup();
    let mut ovg = SourceOvg::new(Vec::new());
    assert_eq!(
        ovg.source_hierarchy_bounds(&mut work, &mut stage).unwrap(),
        [[f64::NEG_INFINITY, f64::INFINITY]; 2],
    );
    let empty = work.usage()[3];
    for [x, y] in [
        [1.0, 45.0],
        [42.0, 23.0],
        [45.0, 0.0],
        [33.0, 8.0],
        [12.0, 7.0],
    ] {
        ovg.add_point(point(x, y), &mut work, &mut stage).unwrap();
    }
    let before = work.usage()[3];
    let [[left, right], [top, bottom]] =
        ovg.source_hierarchy_bounds(&mut work, &mut stage).unwrap();
    assert_eq!([left, top, right, bottom], [1.0, 0.0, 45.0, 45.0]);
    println!(
        "TALA_OVG_STORAGE bounds {empty} {} {left} {top} {right} {bottom}",
        work.usage()[3] - before
    );
}

#[test]
fn source_ovg_visibility_equals_ignores_node_order_and_link_direction() {
    let mut first = SourceOvg::new(Vec::new());
    let points = [
        [10.0, 10.0],
        [10.0, 15.0],
        [10.0, 20.0],
        [15.0, 10.0],
        [20.0, 10.0],
        [20.0, 20.0],
    ];
    let slots = points.map(|[x, y]| first.insert_vertex(point(x, y)));
    let (mut work, mut stage) = setup();
    for [a, b] in [[0, 1], [0, 3], [1, 2], [3, 4], [4, 5], [2, 5]] {
        first
            .connect_metered(slots[a], slots[b], &mut work, &mut stage)
            .unwrap();
    }

    let mut second = SourceOvg::new(Vec::new());
    let mut slots = [usize::MAX; 6];
    for index in [1, 0, 2, 3, 4] {
        let [x, y] = points[index];
        slots[index] = second.insert_vertex(point(x, y));
    }
    let missing_point = visibility_equals(&first, &second);
    assert!(!missing_point);

    slots[5] = second.insert_vertex(point(20.0, 20.0));
    for [a, b] in [[0, 1], [0, 3], [1, 2], [4, 3], [4, 5]] {
        second
            .connect_metered(slots[a], slots[b], &mut work, &mut stage)
            .unwrap();
    }
    let missing_link = visibility_equals(&first, &second);
    assert!(!missing_link);

    second
        .connect_metered(slots[5], slots[2], &mut work, &mut stage)
        .unwrap();
    let complete = visibility_equals(&first, &second);
    assert!(complete);
    println!(
        "TALA_OVG_STORAGE equals {} {} {}",
        u8::from(missing_point),
        u8::from(missing_link),
        u8::from(complete)
    );
}

// D2's Equals helper is test-only. Compare its integer-formatted point
// membership using real source slots and undirected visibility links.
fn visibility_equals(first: &SourceOvg, second: &SourceOvg) -> bool {
    if first.active.len() != second.active.len() || first.edges.len() != second.edges.len() {
        return false;
    }
    let point_key = |graph: &SourceOvg, slot| {
        let Point { x, y } = graph.point(slot);
        [x as i64, y as i64]
    };
    let mut points: FastHashSet<_> = first
        .active
        .iter()
        .map(|&slot| point_key(first, slot))
        .collect();
    for &slot in &second.active {
        points.remove(&point_key(second, slot));
    }
    let mut edges: FastHashSet<_> = first
        .edges
        .iter()
        .map(|edge| edge.ends.map(|slot| point_key(first, slot)))
        .collect();
    for edge in &second.edges {
        let [from, to] = edge.ends.map(|slot| point_key(second, slot));
        edges.remove(&[from, to]);
        edges.remove(&[to, from]);
    }
    points.is_empty() && edges.is_empty()
}
