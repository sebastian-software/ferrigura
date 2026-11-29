// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/graphjson/codec_test.go.

use std::{
    cell::Cell,
    sync::{Arc, Mutex},
};

use super::{
    BASIC, CONTEXT, GraphArena, GraphJsonError, TreeId, decode, deserialize, empty, empty_error,
    encode, marshal, parse, read, tree_chain, wire,
};
use crate::layout_graph::{MAX_EDGES, MAX_NODES, source_views::preflight::PreflightError};
use crate::limits::{CancelReason, Cancellation, MAX_TOPOLOGY_DEPTH, WorkErrorKind};

fn cancelled<T>(result: Result<T, GraphJsonError>) {
    assert!(
        matches!(result, Err(GraphJsonError::Work(error) | GraphJsonError::Preflight(PreflightError::Work(error))) if matches!(error.kind, WorkErrorKind::Cancelled(CancelReason::Cancelled)))
    );
}

fn at_poll(counter: &Cell<usize>, target: usize) -> impl Fn() -> Option<CancelReason> {
    move || {
        counter.set(counter.get() + 1);
        (counter.get() >= target).then_some(CancelReason::Cancelled)
    }
}

fn stays_atomic(arena: &mut GraphArena, trial: impl FnOnce(&mut GraphArena)) {
    let baseline = marshal(arena);
    let first = arena.node_state.as_ptr();
    trial(arena);
    assert_eq!(arena.node_state.as_ptr(), first);
    assert_eq!(marshal(arena), baseline);
    assert_eq!(arena.node_state[0].graph, Some(arena.root()));
}

#[test]
fn serialize_rejects_nil_graph() {
    let expected = "cannot serialize a nil graph";
    assert_eq!(
        empty_error(encode::serialize(None, None)),
        "TALA SerializeGraph requires a context"
    );
    assert_eq!(empty_error(encode::serialize(None, CONTEXT)), expected);
    let stop = || Some(CancelReason::Cancelled);
    assert_eq!(
        empty_error(encode::serialize(None, Some(Cancellation::Poll(&stop)))),
        expected
    );
    assert_eq!(
        empty_error(GraphArena::marshal_source_graph(None, CONTEXT)),
        expected
    );
}

#[test]
fn deserialize_preserves_nil_input_precedence() {
    let stop = || Some(CancelReason::Cancelled);
    let context = Some(Cancellation::Poll(&stop));
    assert_eq!(
        empty_error(decode::deserialize(None, None, context)),
        "cannot deserialize a nil graph"
    );
    assert_eq!(
        empty_error(decode::deserialize(
            Some(&wire::Graph::default()),
            None,
            context
        )),
        "cannot deserialize into a nil graph"
    );
}

#[test]
fn unmarshal_reports_json_error_before_cancellation() {
    let mut arena = read(BASIC);
    let stop = || Some(CancelReason::Cancelled);
    let context = Some(Cancellation::Poll(&stop));
    stays_atomic(&mut arena, |output| {
        assert!(matches!(
            GraphArena::unmarshal_source_graph(br#"{"nodes":"#, Some(output), context),
            Err(GraphJsonError::Json(_))
        ));
    });
    stays_atomic(&mut arena, |output| {
        cancelled(GraphArena::unmarshal_source_graph(
            b"{}",
            Some(output),
            context,
        ));
    });
}

#[test]
fn unmarshal_preserves_exact_panic_sanitizer() {
    let mut arena = read(BASIC);
    let panic_context = || panic!("synthetic context panic");
    stays_atomic(&mut arena, |output| {
        let result = GraphArena::unmarshal_source_graph(
            b"{}",
            Some(output),
            Some(Cancellation::Poll(&panic_context)),
        );
        assert_eq!(
            empty_error(result),
            "deserialize graph failed due to an internal invariant"
        );
    });
}

#[test]
fn unmarshal_rejects_unknown_fields_and_trailing_data() {
    let mut arena = read(BASIC);
    for (input, want) in [
        (
            br#"{"obsolete":true}"#.as_slice(),
            "json: unknown field \"obsolete\"",
        ),
        (br#"{} {}"#.as_slice(), "graph JSON contains trailing data"),
        (br#"null"#.as_slice(), "cannot deserialize a nil graph"),
    ] {
        stays_atomic(&mut arena, |output| {
            assert_eq!(
                empty_error(GraphArena::unmarshal_source_graph(
                    input,
                    Some(output),
                    CONTEXT
                )),
                want
            );
        });
    }
}

#[test]
fn deserialize_rejects_duplicate_ids_and_missing_hierarchy_nodes() {
    let scenarios = [
        (r#"{"nodes":[{}]}"#, "uses reserved node ID 0"),
        (
            r#"{"clusters":{"0":{}},"clusterVessels":{"0":{}}}"#,
            "uses reserved node ID 0",
        ),
        (
            r#"{"nodes":[{"id":1},{"id":2}],"trees":{"1":[{"Node":{},"SentinelEdge":{"id":3,"from":1,"to":2}}]}}"#,
            "uses reserved node ID 0",
        ),
        (
            r#"{"nodes":[{"id":1},{"id":2}],"trees":{"1":[{"Node":{"id":2},"SentinelEdge":{"from":1,"to":2}}]}}"#,
            "uses reserved serialized edge ID 0",
        ),
        (r#"{"nodes":[{"id":1},{"id":1}]}"#, "duplicate node ID 1"),
        (r#"{"edges":[{"id":3},{"id":3}]}"#, "duplicate edge ID 3"),
        (r#"{"edges":[{}]}"#, "uses reserved serialized edge ID 0"),
        (
            r#"{"edges":[{"id":3,"originalId":0}]}"#,
            "invalid original edge ID 0 for serialized ID 3",
        ),
        (
            r#"{"edges":[{"id":-1,"originalId":7}]}"#,
            "invalid original edge ID 7 for serialized ID -1",
        ),
        (
            r#"{"nodes":[{"id":1}],"clusters":{"1":{"Container":1}}}"#,
            "cluster 1 cannot contain itself",
        ),
        (
            r#"{"nodes":[{"id":1},{"id":2}],"sequences":{"1":{"Container":1,"Nodes":[1,2]}}}"#,
            "sequence 1 cannot contain itself",
        ),
        (
            r#"{"nodes":[{"id":1},{"id":2}],"edges":[{"id":3,"from":1,"to":2}],"trees":{"1":[{"Node":{"id":2},"SentinelEdge":{"id":3,"from":1,"to":2}},{"Node":{"id":2},"SentinelEdge":{"id":3,"from":1,"to":2}}]}}"#,
            "tree node 2 has more than one tree owner",
        ),
        (
            r#"{"nodes":[{"id":1}],"clusterVessels":{"2":{"id":2}},"clusters":{"2":{}},"trees":{"1":[{"Node":{"id":2},"SentinelEdge":{"id":3,"from":1,"to":2}}]}}"#,
            "tree node 2 repeats a non-top-level node record",
        ),
        (
            r#"{"hierarchies":[{"Levels":{"9":1}}]}"#,
            "hierarchy references missing node 9",
        ),
        (
            r#"{"nodes":[{"id":1}],"hierarchies":[{"Levels":{"1":0}},{"Levels":{"1":0}}]}"#,
            "hierarchy node 1 appears in both hierarchy 0 and hierarchy 1",
        ),
        (
            r#"{"nodes":[{"id":1},{"id":2}],"hierarchies":[{"Levels":{"1":0,"2":1}},{"Levels":{"2":0}}]}"#,
            "hierarchy node 2 appears in both hierarchy 0 and hierarchy 1",
        ),
        (
            r#"{"sequences":{"9":{}},"sequenceVessels":{"9":{"id":9}}}"#,
            "sequence 9 has 0 steps; want at least 2",
        ),
    ];
    for (input, want) in scenarios {
        let fixture = parse(input);
        let result = decode::deserialize(Some(&fixture), Some(&mut empty()), CONTEXT);
        let message = empty_error(result);
        assert!(message.contains(want), "{input}: {message}");
    }
}

#[test]
fn deserialize_checks_cancellation_during_reconstruction() {
    let fixture = wire::Graph {
        nodes: (1..=1000)
            .map(|id| wire::Node {
                id,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let mut output = read(BASIC);
    let preflight = Cell::new(0);
    super::super::preflight::validate(
        &fixture,
        Cancellation::Poll(&at_poll(&preflight, usize::MAX)),
    )
    .unwrap();
    let cancel = Cell::new(0);
    let at = preflight.get() + 2;
    let cancel = at_poll(&cancel, at);
    stays_atomic(&mut output, |output| {
        cancelled(decode::deserialize(
            Some(&fixture),
            Some(output),
            Some(Cancellation::Poll(&cancel)),
        ));
    });
}

#[test]
fn deserialize_route_cancellation_is_atomic() {
    let mut fixture = parse(BASIC);
    fixture.edges[0].points = Some(
        (0..1024)
            .map(|i| {
                Some(wire::WirePoint {
                    x: f64::from(i),
                    y: f64::from(i),
                })
            })
            .collect(),
    );
    let mut output = read(BASIC);
    output.view_mut(output.root()).cell_size = 17.0;
    let count = Cell::new(0);
    super::super::preflight::validate(&fixture, Cancellation::Poll(&at_poll(&count, usize::MAX)))
        .unwrap();
    let during_route = count.get() + 2;
    let reached = Cell::new(0);
    let halt = at_poll(&reached, during_route);
    stays_atomic(&mut output, |output| {
        cancelled(decode::deserialize(
            Some(&fixture),
            Some(output),
            Some(Cancellation::Poll(&halt)),
        ));
    });
    assert_eq!(reached.get(), during_route);
}

#[test]
fn deserialize_preserves_destination_mutex() {
    let first = wire::Graph {
        crossing_cost: -1.0,
        turn_cost: -2.0,
        non_center_port_cost: -3.0,
        ..Default::default()
    };
    let output = Arc::new(Mutex::new(deserialize(&first)));
    let retained = Arc::clone(&output);
    let next = wire::Graph {
        nodes: vec![wire::Node {
            id: 1,
            ..Default::default()
        }],
        crossing_cost: 11.0,
        turn_cost: 12.0,
        non_center_port_cost: 13.0,
        ..Default::default()
    };
    decode::deserialize(Some(&next), Some(&mut output.lock().unwrap()), CONTEXT).unwrap();
    assert!(Arc::ptr_eq(&retained, &output));
    let observed = std::thread::spawn(move || {
        let arena = retained.lock().unwrap();
        let root = arena.root();
        assert_eq!(
            arena.node_state[arena.view(root).nodes[0]].graph,
            Some(root)
        );
        let costs = arena.view(root).routing_costs();
        [costs.crossing, costs.turn, costs.non_center_port]
    })
    .join()
    .unwrap();
    assert_eq!(observed, [11.0, 12.0, 13.0]);
}

#[test]
fn deserialize_accepts_maximum_iterative_tree_depth() {
    let fixture = tree_chain(MAX_TOPOLOGY_DEPTH as i64);
    let graph = deserialize(&fixture);
    assert_eq!(
        graph.node_to_tree(graph.root()).unwrap().len(),
        MAX_TOPOLOGY_DEPTH
    );
    let bytes = serde_json::to_vec(&fixture).unwrap();
    let mut reread = empty();
    GraphArena::unmarshal_source_graph(&bytes, Some(&mut reread), CONTEXT).unwrap();
    assert_eq!(
        reread.node_to_tree(reread.root()).unwrap().len(),
        MAX_TOPOLOGY_DEPTH
    );
}

#[test]
fn deserialize_preflight_bounds_records_before_reconstruction() {
    for (fixture, detail) in [
        (
            wire::Graph {
                nodes: vec![wire::Node::default(); MAX_NODES + 1],
                ..Default::default()
            },
            "node records exceed limit",
        ),
        (
            wire::Graph {
                edges: vec![wire::Edge::default(); MAX_EDGES + 1],
                ..Default::default()
            },
            "edge records exceed limit",
        ),
    ] {
        let mut output = read(BASIC);
        stays_atomic(&mut output, |output| {
            assert!(
                empty_error(decode::deserialize(Some(&fixture), Some(output), CONTEXT))
                    .contains(detail)
            );
        });
    }
}

#[test]
fn serialize_cancels_during_bounded_walks() {
    let nodes = wire::Graph {
        nodes: (1..=130)
            .map(|id| wire::Node {
                id,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let nodes = deserialize(&nodes);
    let count = Cell::new(0);
    let measure = at_poll(&count, usize::MAX);
    nodes
        .validate_source_view(nodes.root(), Cancellation::Poll(&measure), "SerializeGraph")
        .unwrap();
    let reference_collection = count.get() + 2;
    let reached = Cell::new(0);
    let halt = at_poll(&reached, reference_collection);
    cancelled(encode::serialize(
        Some((&nodes, nodes.root())),
        Some(Cancellation::Poll(&halt)),
    ));
    assert_eq!(reached.get(), reference_collection);

    let tree = deserialize(&tree_chain(130));
    let count = Cell::new(0);
    let count_all = at_poll(&count, usize::MAX);
    encode::serialize(
        Some((&tree, tree.root())),
        Some(Cancellation::Poll(&count_all)),
    )
    .unwrap();
    let tree_encoding = count.get() - 1;
    let reached = Cell::new(0);
    let halt = at_poll(&reached, tree_encoding);
    cancelled(encode::serialize(
        Some((&tree, tree.root())),
        Some(Cancellation::Poll(&halt)),
    ));
    assert_eq!(reached.get(), tree_encoding);
}

fn invalid_tree(expected: &str, edit: impl FnOnce(&mut GraphArena)) {
    let mut arena = deserialize(&tree_chain(2));
    edit(&mut arena);
    let error = empty_error(encode::serialize(Some((&arena, arena.root())), CONTEXT));
    assert!(error.contains(expected), "{error}, want {expected}");
}

#[test]
fn serialize_rejects_hostile_tree_topology_before_encoding() {
    let mut deep = deserialize(&tree_chain(MAX_TOPOLOGY_DEPTH as i64));
    let last = deep.tree_records.len() - 1;
    let extra = TreeId(last + 1);
    deep.tree_records[last].children = vec![extra].into();
    deep.tree_records
        .push(crate::layout_graph::source_views::TreeView {
            node: deep.tree_records[last].node,
            parent: Some(TreeId(last)),
            children: Default::default(),
            sentinel_edge: deep.tree_records[last].sentinel_edge,
            orientation: None,
        });
    assert!(
        empty_error(encode::serialize(Some((&deep, deep.root())), CONTEXT))
            .contains("tree depth exceeds limit")
    );
    invalid_tree("tree child cycle", |tree| {
        tree.tree_records[1].children.push(TreeId(0))
    });
    invalid_tree("nil tree child", |tree| {
        tree.tree_records[0].children.push(TreeId(usize::MAX))
    });
    invalid_tree("nil sentinel edge", |tree| {
        tree.tree_records[0].sentinel_edge = None
    });
}

#[test]
fn serialize_rejects_non_forest_tree_ownership_before_encoding() {
    let mut dag = deserialize(&tree_chain(42));
    for record in &mut dag.tree_records {
        if let Some(&child) = record.children.first() {
            record.children.push(child);
        }
    }
    assert!(
        empty_error(encode::serialize(Some((&dag, dag.root())), CONTEXT))
            .contains("repeated under one parent")
    );
    invalid_tree("more than one root", |tree| {
        tree.trees_mut(tree.root())
            .get_mut(&Some(0))
            .unwrap()
            .push(TreeId(0))
    });
    invalid_tree("inconsistent parent", |tree| {
        tree.tree_records[1].parent = None
    });
    invalid_tree("do not cover", |tree| {
        tree.replace_node_to_tree(tree.root(), [(1, TreeId(0))].into_iter().collect())
    });
    invalid_tree("does not match the tree node", |tree| {
        tree.replace_node_to_tree(
            tree.root(),
            [(1, TreeId(0)), (2, TreeId(0))].into_iter().collect(),
        )
    });
}
