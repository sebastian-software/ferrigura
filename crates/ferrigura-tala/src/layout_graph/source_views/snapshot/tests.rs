// SPDX-License-Identifier: MPL-2.0
// Observer: tools/tala-pilot/trace-source-topology-snapshot-test.go.txt.

use std::cell::Cell;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::super::tests::arena;
use super::super::{ClusterView, Direction, SequenceView, SourceEdgeAbduction, TreeView};
use super::*;
use crate::Point;
use crate::limits::{CancelReason, Cancellation, WorkErrorKind};

fn fixture(capacity: usize) -> GraphArena {
    let mut arena = arena(13, &[[0, 1], [7, 6], [8, 9]]);
    let root = arena.root();
    let entities = arena.view(root).entities;
    arena.view_mut(root).nodes = vec![0, 1];
    arena.view_mut(root).edges = vec![0];
    arena.containers_mut(root).clear();
    arena.containers_mut(root).insert(None, vec![0, 1]);
    arena.containers_mut(root).insert(Some(0), vec![2]);
    arena.ordered_graph.nodes[2].parent = Some(0);
    for node in &mut arena.ordered_graph.nodes[6..=9] {
        node.incident_edges.clear();
    }
    arena.node_state[1].nears.insert(3);
    let mut points = Vec::with_capacity(capacity);
    points.extend([Point { x: 0.0, y: 0.0 }, Point { x: 40.0, y: 20.0 }]);
    arena.edge_routes.insert(0, points);

    arena.cluster_records.push(ClusterView {
        vessel: Some(4),
        nodes: vec![2].into(),
        abductions: Default::default(),
        arrangement: None,
        ..ClusterView::default()
    });
    arena
        .tables
        .clusters
        .get_mut(entities.clusters)
        .insert(4, ClusterId(0));
    arena.node_state[2].cluster = Some(ClusterId(0));
    arena.sequence_records.push(SequenceView {
        vessel: Some(5),
        container: Some(0),
        nodes: vec![7].into(),
        owner: Some(root),
        abductions: vec![SourceEdgeAbduction {
            identity: SourceEdgeAbduction::new_identity(),
            edge: 1,
            original_from: Some(7),
            original_to: None,
            current_from: Some(7),
            current_to: Some(6),
        }]
        .into(),
    });
    arena.sequences_mut(root).insert(5, SequenceId(0));
    arena.node_state[7].sequence = Some(SequenceId(0));
    arena.tree_records.extend([
        TreeView {
            node: 8,
            parent: None,
            children: vec![TreeId(1)].into(),
            sentinel_edge: None,
            orientation: None,
        },
        TreeView {
            node: 9,
            parent: Some(TreeId(0)),
            children: Default::default(),
            sentinel_edge: Some(2),
            orientation: None,
        },
    ]);
    arena
        .tables
        .trees
        .get_mut(entities.trees)
        .insert(None, vec![TreeId(0)].into());
    arena.view_mut(root).entities.node_to_tree = Some(
        arena
            .tables
            .node_to_tree
            .insert([(9, TreeId(1))].into_iter().collect()),
    );
    arena
        .tables
        .hubs
        .get_mut(entities.hubs)
        .insert(0, vec![10].into());
    arena.view_mut(root).entities.common_uncle_siblings = Some(
        arena.tables.common_uncle_siblings.insert(
            [(1, std::sync::Arc::new(vec![0, 11].into()))]
                .into_iter()
                .collect(),
        ),
    );
    arena
        .tables
        .directions
        .get_mut(entities.directions)
        .insert(Some(11), Direction::Left);
    arena
}

fn work(limit: i64) -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "snapshot", limit).unwrap()
}

#[test]
fn source_topology_snapshot_tracks_hidden_nodes_at_each_work_limit() {
    for (route_capacity, total) in [(5, 147), (520, 662)] {
        let mut arena = fixture(route_capacity);
        let root = arena.root();
        for limit in 0..=total + 1 {
            let mut capture_work = work(limit);
            let mut charge_work = work(limit);
            let captured = arena.topology_transaction(root, &mut capture_work, |_, _| Ok(()));
            let charged = arena.charge_topology_snapshot(root, &mut charge_work, Some(11));
            let charged = charged.map(|tracked| assert!(tracked));
            assert_eq!(
                captured, charged,
                "capacity {route_capacity}, limit {limit}"
            );
            assert_eq!(captured.is_ok(), limit >= total);
            assert_eq!(
                capture_work.used(),
                if limit < total { limit + 1 } else { total }
            );
            assert_eq!(capture_work.used(), charge_work.used());
        }
        assert!(
            !arena
                .charge_topology_snapshot(root, &mut work(total), Some(12))
                .unwrap()
        );
    }
}

#[test]
fn source_topology_snapshot_preserves_capture_and_bulk_charge_polls() {
    for (capacity, total, capture_points, charge_points) in [
        (5, 147, vec![64, 128, 147, 147], vec![64, 147, 147, 147]),
        (
            520,
            662,
            vec![64, 128, 192, 256, 320, 384, 448, 512, 576, 640, 662, 662],
            vec![64, 662, 662, 662],
        ),
    ] {
        let mut arena = fixture(capacity);
        let root = arena.root();
        for (charge, points) in [(false, capture_points), (true, charge_points)] {
            for (index, expected) in points.iter().enumerate() {
                let polls = Cell::new(0);
                let cancelled = || {
                    polls.set(polls.get() + 1);
                    (polls.get() == index + 2).then_some(CancelReason::Cancelled)
                };
                let mut guard =
                    WorkGuard::new(Cancellation::Poll(&cancelled), "snapshot", total).unwrap();
                let outcome = if charge {
                    arena
                        .charge_topology_snapshot(root, &mut guard, None)
                        .map(|_| ())
                } else {
                    arena.topology_transaction(root, &mut guard, |_, _| {
                        panic!("snapshot must observe cancellation before mutation")
                    })
                };
                assert!(
                    matches!(outcome, Err(SnapshotError::Work(error)) if error.kind == WorkErrorKind::Cancelled(CancelReason::Cancelled))
                );
                assert_eq!(guard.used(), *expected);
            }
        }
    }
}

#[test]
fn source_topology_snapshot_restores_shared_route_point_objects_and_initialized_tail() {
    use std::sync::{Arc, RwLock};

    use crate::layout_graph::source_views::edge_routes::EdgeRoute;

    let mut arena = fixture(5);
    let root = arena.root();
    let first = Arc::new(RwLock::new(Point { x: 0.0, y: 0.0 }));
    let tail = Arc::new(RwLock::new(Point { x: 99.0, y: 99.0 }));
    let route = EdgeRoute::from_shared_source_points(
        vec![first.clone(), tail.clone(), tail.clone(), tail.clone()],
        1,
    );
    let original = (
        route.as_ptr(),
        route.capacity(),
        route.initialized_backing().to_vec(),
    );
    arena.edge_routes.insert(0, route);

    let result = arena.topology_transaction(root, &mut work(i64::MAX), |arena, _| {
        let route = arena.edge_routes.get_mut(&0).unwrap();
        route.edit_shared_source_point(0, Point { x: 123.0, y: 0.0 });
        assert_eq!(first.read().unwrap().x, 123.0);
        route.push(Point { x: 5.0, y: 5.0 });
        assert!(!Arc::ptr_eq(&route.source_points()[1], &tail));
        route.edit_shared_source_point(2, Point { x: 100.0, y: 101.0 });
        assert_eq!(tail.read().unwrap().x, 100.0);
        assert_eq!(
            route.initialized_backing()[2],
            route.initialized_backing()[3]
        );
        Err::<(), _>(SnapshotError::InvalidReference("trial"))
    });
    assert_eq!(result, Err(SnapshotError::InvalidReference("trial")));
    let restored = &arena.edge_routes[&0];
    assert_eq!(restored.len(), 1);
    assert_eq!(
        (restored.as_ptr(), restored.capacity()),
        (original.0, original.1)
    );
    assert_eq!(restored.initialized_backing(), original.2);
    assert!(Arc::ptr_eq(&restored.source_points()[0], &first));
    assert!(
        restored.source_points()[1..]
            .iter()
            .all(|point| Arc::ptr_eq(point, &tail))
    );
    assert_eq!(*first.read().unwrap(), original.2[0]);
    assert_eq!(*tail.read().unwrap(), original.2[1]);
}

#[test]
fn source_topology_snapshot_restores_values_and_shared_storage() {
    let mut arena = fixture(5);
    let root = arena.root();
    let peer = arena.new_view();
    arena.copy_entities_from(peer, root);
    let node_ref = arena.view(root).nodes.as_ptr();
    let route_ref = arena.edge_routes[&0].as_ptr();
    let children_ref = arena.containers(root)[&Some(0)].as_ptr();
    let retained_near = arena.node_state[1].nears.clone();
    let expected_tables = arena.view(root).entities;
    let anchored = crate::layout_graph::source_views::EdgeLabelState {
        anchor: Some(crate::route_output::Anchor::OutsideTopCenter),
        percentage: 0.5,
        fixed: true,
    };
    arena.edge_labels.insert(0, anchored);
    let endpoints = crate::layout_graph::source_views::EdgeEndpointLabels {
        size: [None, Some([25.125, 12.75])],
        text_bytes: [0, 17],
        stroke_width: Some(4),
    };
    arena.edge_endpoint_labels.insert(0, endpoints);
    arena
        .edge_arrowheads
        .insert(0, ["none".into(), "triangle".into()]);
    let metadata = crate::layout_graph::source_views::EdgeRouteMetadata {
        appearance: crate::layout_graph::Appearance {
            stroke_width: Some("004".into()),
            ..Default::default()
        },
        endpoint_text: [None, Some("a measured label".into())],
        label_has_fill: true,
    };
    arena.edge_route_metadata.insert(0, metadata.clone());
    let mut guard = work(147);

    let result = arena.topology_transaction(root, &mut guard, |arena, guard| {
        assert_eq!(guard.used(), 147);
        arena.edge_routes.get_mut(&0).unwrap()[0].x = 1234.0;
        arena
            .edge_routes
            .insert(0, vec![Point { x: 90.0, y: 90.0 }]);
        arena.edge_routes.insert(1, Vec::new());
        arena.edge_labels.clear();
        arena.edge_labels.insert(1, anchored);
        arena.edge_endpoint_labels.remove(&0);
        arena.edge_endpoint_labels.insert(1, endpoints);
        arena.edge_arrowheads.get_mut(&0).unwrap()[1] = "diamond".into();
        arena
            .edge_arrowheads
            .insert(1, ["triangle".into(), "triangle".into()]);
        arena.edge_route_metadata.remove(&0);
        arena.edge_route_metadata.insert(1, metadata.clone());
        arena.view_mut(root).nodes[0] = 11;
        arena.view_mut(root).nodes = Vec::new();
        arena.view_mut(root).edges = Vec::new();
        arena.view_mut(root).cell_size = 777.0;
        arena.view_mut(root).is_root_hierarchy = true;
        arena.view_mut(root).routing_costs_mut().crossing = 99.0;
        arena.containers_mut(root).get_mut(&Some(0)).unwrap()[0] = 11;
        assert_eq!(arena.containers(peer)[&Some(0)], [11]);
        arena.view_mut(root).entities.containers =
            arena.tables.containers.insert(Default::default());
        arena.sequence_records[0].nodes[0] = 11;
        arena.sequence_records[0].abductions[0].original_from = None;
        arena.ordered_graph.nodes[7].width = 66.0;
        arena.ordered_graph.nodes[3].height = 77.0;
        arena.ordered_graph.nodes[12].height = 88.0;
        arena.node_state[1].nears.clear();
        arena.tree_records[1].orientation = Some(Direction::Left);
        arena
            .ordered_graph
            .nodes
            .push(arena.ordered_graph.nodes[12].clone());
        arena.node_state.push(Default::default());
        arena.replace_sequences(root, Default::default());
        Err::<(), _>(SnapshotError::InvalidReference("stage"))
    });
    assert_eq!(result, Err(SnapshotError::InvalidReference("stage")));
    assert_eq!(arena.view(root).nodes, [0, 1]);
    assert_eq!(arena.view(root).nodes.as_ptr(), node_ref);
    assert_eq!(arena.view(root).edges, [0]);
    assert_eq!(arena.view(root).entities, expected_tables);
    assert_eq!(arena.view(root).cell_size, 0.0);
    assert!(!arena.view(root).is_root_hierarchy);
    assert_eq!(arena.view(root).routing_costs().crossing, 99.0);
    assert_eq!(arena.containers(root)[&Some(0)], [2]);
    assert_eq!(arena.containers(peer)[&Some(0)].as_ptr(), children_ref);
    assert_eq!(arena.edge_routes[&0].as_ptr(), route_ref);
    assert_eq!(arena.edge_routes[&0][0].x, 0.0);
    assert_eq!(arena.edge_routes[&0].capacity(), 5);
    assert!(!arena.edge_routes.contains_key(&1));
    assert_eq!(arena.edge_labels.get(&0), Some(&anchored));
    assert!(!arena.edge_labels.contains_key(&1));
    assert_eq!(arena.edge_endpoint_labels.get(&0), Some(&endpoints));
    assert!(!arena.edge_endpoint_labels.contains_key(&1));
    assert_eq!(
        arena
            .edge_arrowheads
            .get(&0)
            .unwrap()
            .each_ref()
            .map(String::as_str),
        ["none", "triangle"]
    );
    assert!(!arena.edge_arrowheads.contains_key(&1));
    assert_eq!(arena.edge_route_metadata.get(&0), Some(&metadata));
    assert!(!arena.edge_route_metadata.contains_key(&1));

    assert_eq!(arena.sequences(root)[&5], SequenceId(0));
    assert_eq!(arena.sequence_records[0].nodes, [7]);
    assert_eq!(
        arena.sequence_records[0].abductions[0].original_from,
        Some(7)
    );
    assert_eq!(arena.ordered_graph.nodes[7].width, 10.0);
    assert_eq!(arena.ordered_graph.nodes[3].height, 10.0);
    assert_eq!(arena.ordered_graph.nodes[12].height, 88.0);
    assert_eq!(arena.ordered_graph.nodes.len(), 13);
    assert_eq!(arena.node_state[1].nears, retained_near);
    assert_eq!(arena.tree_records[1].orientation, None);
}

#[test]
fn source_topology_snapshot_restores_before_unwinding() {
    let mut arena = fixture(5);
    let root = arena.root();
    let witness = "snapshot unwind";
    let result = catch_unwind(AssertUnwindSafe(|| {
        arena.topology_transaction::<(), SnapshotError>(root, &mut work(147), |arena, _| {
            arena.edge_routes.clear();
            std::panic::panic_any(witness)
        })
    }));
    assert_eq!(result.unwrap_err().downcast_ref::<&str>(), Some(&witness));
    assert_eq!(arena.edge_routes[&0].len(), 2);
    assert_eq!(arena.edge_routes[&0].capacity(), 5);
}

#[test]
fn source_topology_snapshot_rejects_active_limit_before_charging() {
    let mut arena = fixture(5);
    let root = arena.root();
    arena.view_mut(root).edges.resize(MAX_EDGES + 1, 0);
    let mut guard = work(1);
    assert_eq!(
        arena.charge_topology_snapshot(root, &mut guard, None),
        Err(SnapshotError::CollectionLimit("primary edge"))
    );
    assert_eq!(guard.used(), 0);
}

#[test]
fn cluster_abduction_keeps_a_hidden_endpoint_inside_the_snapshot() {
    let mut arena = fixture(5);
    let root = arena.root();
    arena.cluster_records[0]
        .abductions
        .push(SourceEdgeAbduction {
            identity: SourceEdgeAbduction::new_identity(),
            edge: 0,
            original_from: Some(12),
            original_to: None,
            current_from: None,
            current_to: None,
        });
    let mut charged = work(1_000);
    assert!(
        arena
            .charge_topology_snapshot(root, &mut charged, Some(12))
            .unwrap()
    );
    let mut capture = work(1_000);
    let original_height = arena.ordered_graph.nodes[12].height;
    let result = arena.topology_transaction(root, &mut capture, |arena, _| {
        arena.cluster_records[0].abductions.clear();
        arena.ordered_graph.nodes[12].height += 3.0;
        Err::<(), _>(SnapshotError::InvalidReference("stage"))
    });
    assert!(result.is_err());
    assert_eq!(capture.used(), charged.used());
    assert_eq!(
        arena.cluster_records[0].abductions[0].original_from,
        Some(12)
    );
    assert_eq!(arena.ordered_graph.nodes[12].height, original_height);
}

#[test]
fn hierarchy_snapshot_tracks_shared_members_and_restores_the_owned_level_map() {
    use super::super::{HierarchyId, HierarchyView};

    let mut arena = fixture(5);
    let root = arena.root();
    let external = arena.new_view();
    arena.node_state[12].graph = Some(external);
    let id = HierarchyId(0);
    let levels = [(0, 0), (9, 1), (12, 2)].into_iter().collect();
    arena.hierarchy_records.push(HierarchyView {
        levels,
        level_count: 3,
    });
    for node in [0, 9, 12] {
        arena.node_state[node].hierarchy = Some(id);
    }

    let mut charge = work(1_000);
    assert!(
        arena
            .charge_topology_snapshot(root, &mut charge, Some(12))
            .unwrap()
    );
    let original_levels = arena.hierarchy_records[0].levels.clone();
    let mut transaction_work = work(1_000);
    let result = arena.topology_transaction_with_owned_nodes(
        root,
        &mut transaction_work,
        |arena, _, owned| {
            // Node 9 is detached but retains its source graph. Node 12 is
            // reachable from the hierarchy's levels but belongs to another view.
            assert!(owned.contains(&0));
            assert!(owned.contains(&9));
            assert!(!owned.contains(&12));
            arena.hierarchy_records[0].levels.remove(&0);
            arena.hierarchy_records[0].levels.remove(&9);
            arena.hierarchy_records[0].level_count = 9;
            arena.node_state[12].hierarchy = None;
            arena.hierarchy_records.push(HierarchyView::default());
            Err::<(), _>(SnapshotError::InvalidReference("injected"))
        },
    );
    assert_eq!(result, Err(SnapshotError::InvalidReference("injected")));
    assert_eq!(arena.hierarchy_records.len(), 1);
    assert_eq!(arena.hierarchy_records[0].level_count, 3);
    assert_eq!(arena.hierarchy_records[0].levels, original_levels);
    for node in [0, 9, 12] {
        assert_eq!(arena.node_state[node].hierarchy, Some(id));
    }
    assert_eq!(arena.node_state[12].graph, Some(external));
    let mut capture = work(1_000);
    let result = arena.topology_transaction(root, &mut capture, |_, _| Ok::<_, SnapshotError>(()));
    assert!(result.is_ok());
    assert_eq!(capture.used(), charge.used());
}

#[test]
fn source_topology_snapshot_tracks_shared_herd_pair_nodes_and_restores_the_record() {
    use super::super::{HerdAssignment, HerdId, HerdOrientation};
    use crate::layout_graph::HerdSide;

    let mut arena = arena(4, &[]);
    let root = arena.root();
    arena.view_mut(root).nodes.truncate(2);
    arena.containers_mut(root).insert(None, vec![0, 1]);
    for state in &mut arena.node_state[2..] {
        state.graph = None;
    }
    arena.herd_records.push(HerdAssignment {
        orientation: HerdOrientation::Side(HerdSide::Right),
        value: 13.0,
        opposite_side_paired: HashSet::from([2]),
        same_side_paired: HashSet::from([3]),
    });
    arena.node_state[0].herd = Some(HerdId(0));
    arena.node_state[1].herd = Some(HerdId(0));
    arena
        .validate_source_view(root, Cancellation::None, "herd snapshot")
        .unwrap();

    for limit in 0..=37 {
        let mut full = work(limit);
        let mut charge = work(limit);
        let planned = arena.charge_topology_snapshot(root, &mut charge, Some(3));
        let retained =
            arena.topology_transaction(root, &mut full, |_, _| Ok::<(), SnapshotError>(()));
        assert_eq!(planned.map(|tracked| assert!(tracked)), retained);
        assert_eq!(full.used(), if limit < 36 { limit + 1 } else { 36 });
        assert_eq!(full.used(), charge.used());
        assert_eq!(retained.is_ok(), limit >= 36);
    }
    assert!(
        arena
            .charge_topology_snapshot(root, &mut work(36), Some(2))
            .unwrap()
    );

    let shared = arena.herd_records[0].clone();
    let same = std::ptr::from_ref(
        arena.herd_records[0]
            .same_side_paired
            .iter()
            .next()
            .unwrap(),
    );
    let opposite = std::ptr::from_ref(
        arena.herd_records[0]
            .opposite_side_paired
            .iter()
            .next()
            .unwrap(),
    );
    let abort = SnapshotError::InvalidReference("abort after herd writes");
    let result = arena.topology_transaction(root, &mut work(36), |arena, _| {
        arena.node_state[0].herd = Some(HerdId(1));
        arena.node_state[1].herd = None;
        arena.herd_records.push(HerdAssignment::default());
        let state = &mut arena.herd_records[0];
        state.value = 99.0;
        state.orientation = HerdOrientation::Side(HerdSide::Bottom);
        state.same_side_paired.clear();
        state.opposite_side_paired = HashSet::from([0]);
        arena.ordered_graph.nodes[3].width = 42.0;
        Err::<(), _>(abort)
    });
    assert_eq!(result, Err(abort));
    assert_eq!(arena.node_state[0].herd, Some(HerdId(0)));
    assert_eq!(arena.node_state[1].herd, Some(HerdId(0)));
    assert_eq!(arena.herd_records, [shared]);
    assert_eq!(
        std::ptr::from_ref(
            arena.herd_records[0]
                .same_side_paired
                .iter()
                .next()
                .unwrap()
        ),
        same
    );
    assert_eq!(
        std::ptr::from_ref(
            arena.herd_records[0]
                .opposite_side_paired
                .iter()
                .next()
                .unwrap()
        ),
        opposite
    );
    assert_eq!(arena.ordered_graph.nodes[3].width, 10.0);

    arena.herd_records[0].same_side_paired.insert(99);
    assert!(matches!(
        arena.validate_source_view(root, Cancellation::None, "herd snapshot"),
        Err(super::super::preflight::PreflightError::MissingRecord(
            "node"
        ))
    ));
}

#[test]
fn source_geometry_snapshot_rolls_back_bodies_routes_and_policy_only() {
    use crate::Error;
    use crate::layout_graph::Arrangement;

    for panic in [false, true] {
        let mut arena = fixture(5);
        let root = arena.root();
        let node_ref = arena.view(root).nodes.as_ptr();
        let route_ref = arena.edge_routes[&0].as_ptr();
        let incident = arena.ordered_graph.edges[1].clone();
        arena.ordered_graph.nodes[7].incident_edges.push(1);
        let dimensions = arena.ordered_graph.nodes[7].width;
        let origin = arena.node_state[7].top_left;
        arena.edge_columns.insert(0, [Some(2), None]);
        let labels = crate::layout_graph::source_views::EdgeEndpointLabels {
            size: [Some([12.0, 20.0]), None],
            text_bytes: [0, 17],
            stroke_width: None,
        };
        arena.edge_endpoint_labels.insert(0, labels);
        let mut guard = work(1000);

        let mutate = || {
            arena.geometry_transaction(root, &mut guard, |arena, work| {
                arena.view_mut(root).nodes.reverse();
                arena.view_mut(root).cell_size = 333.0;
                arena.node_state[7].top_left = Some(Point { x: 0.0, y: 4.0 });
                arena.ordered_graph.nodes[7].width = 20.0;
                arena.cluster_records[0].desired_arrangement = Some(Arrangement::Column);
                arena.cluster_records[0].padding = 77.0;
                arena.tree_records[1].orientation = Some(Direction::Left);
                arena.edge_routes.get_mut(&0).unwrap()[0].x = 3.0;
                arena.edge_columns.remove(&0);
                arena.edge_endpoint_labels.remove(&0);
                arena.ordered_graph.edges[1].target_arrow = true;
                work.step().unwrap();
                assert!(!panic, "simulated alignment panic");
                Err::<(), _>(Error::WorkLimit)
            })
        };
        let result = catch_unwind(AssertUnwindSafe(mutate));
        if panic {
            assert!(result.is_err());
        } else {
            assert!(matches!(result, Ok(Err(Error::WorkLimit))));
        }
        assert_eq!(arena.view(root).nodes, [0, 1]);
        assert_eq!(arena.view(root).nodes.as_ptr(), node_ref);
        assert_eq!(arena.view(root).cell_size, 333.0);
        assert_eq!(arena.node_state[7].top_left, origin);
        assert_eq!(arena.ordered_graph.nodes[7].width, dimensions);
        assert_eq!(arena.cluster_records[0].desired_arrangement, None);
        assert_eq!(arena.cluster_records[0].padding, 0.0);
        assert_eq!(arena.tree_records[1].orientation, None);
        assert_eq!(arena.edge_routes[&0].as_ptr(), route_ref);
        assert_eq!(arena.edge_routes[&0][0].x, 0.0);
        assert_eq!(arena.edge_columns[&0], [Some(2), None]);
        assert_eq!(arena.edge_endpoint_labels[&0], labels);
        assert_eq!(arena.ordered_graph.edges[1], incident);
        assert!(guard.used() > 1);
    }
}

#[test]
fn source_geometry_snapshot_retains_unmodified_backings_on_commit() {
    let mut arena = fixture(5);
    let root = arena.root();
    let node_ref = arena.view(root).nodes.as_ptr();
    let route_ref = arena.edge_routes[&0].as_ptr();
    let point = Point { x: 7.0, y: 13.0 };
    let mut guard = work(1000);
    arena
        .geometry_transaction(root, &mut guard, |arena, _| {
            arena.node_state[7].top_left = Some(point);
            Ok(())
        })
        .unwrap();
    assert_eq!(arena.view(root).nodes.as_ptr(), node_ref);
    assert_eq!(arena.edge_routes[&0].as_ptr(), route_ref);
    assert_eq!(arena.node_state[7].top_left, Some(point));
}

#[test]
fn source_layout_scratch_bounds_the_transaction_record_stack() {
    drop(GEOMETRY_RECORD_STACK.with(Cell::take));
    let mut stack = ScratchLease::<GeometryRecordStack>::new();
    stack.nodes.reserve_exact(MAX_RETAINED_ENTRIES + 1);
    drop(stack);
    assert!(GEOMETRY_RECORD_STACK.with(Cell::take).is_none());
    println!("TALA_SOURCE_LAYOUT_SCRATCH bounded record stack dropped");
}
