// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/result_test.go.

use serde::Deserialize;
use serde_json::{Value, json};

use super::AuthoredPositionedGraph;
use crate::Error;
use crate::layout_graph::{LayoutGraph, source_views::GraphArena};
use crate::limits::{CancelReason, Cancellation};
use crate::source_engine::{
    SourceStartup, ordinary_seed::SourceSeed, projection::SourceLayoutBindings,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoLifecycle {
    input: String,
    fixed_input: String,
    fixed_result: String,
    clone_widths: [f64; 2],
    completed_input_unchanged: bool,
    canceled_input_unchanged: bool,
    canceled_run: bool,
    canceled_apply: bool,
    area: f64,
    object_identities_kept: bool,
    edge_identities_kept: bool,
    objects: Vec<[f64; 4]>,
    route: Vec<[f64; 2]>,
}

fn capture() -> GoLifecycle {
    serde_json::from_str(include_str!("../pinned-seed-lifecycle.json")).unwrap()
}

fn decode(wire: &str) -> GraphArena {
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
    });
    GraphArena::unmarshal_source_graph(wire.as_bytes(), Some(&mut arena), Some(Cancellation::None))
        .unwrap();
    arena
}

fn encode(arena: &GraphArena) -> Vec<u8> {
    GraphArena::marshal_source_graph(Some((arena, arena.root())), Some(Cancellation::None)).unwrap()
}

fn transaction_host() -> AuthoredPositionedGraph {
    let cases: Vec<Value> = serde_json::from_str(include_str!("../pinned-cases.json")).unwrap();
    let mut input = cases
        .into_iter()
        .find(|case| case["name"] == "TestSuccessfulLayoutPreservesD2Identity")
        .unwrap()["scenario"]["input"]
        .take();
    input["graph"]["edges"].as_array_mut().unwrap().truncate(1);
    let edges = input["edges"].as_array_mut().unwrap();
    edges.truncate(1);
    edges[0].as_object_mut().unwrap().remove("style");
    input["edgeOrder"] = json!([0]);
    serde_json::from_value(input).unwrap()
}

fn host_values(host: &AuthoredPositionedGraph) -> Value {
    json!({
        "graph": format!("{:?}", host.graph),
        "objects": (0..host.objects.len()).map(|slot| host.object_layout(slot)).collect::<Vec<_>>(),
        "edges": (0..host.edges.len()).map(|slot| host.edge_route(slot)).collect::<Vec<_>>(),
        "edgeOrder": host.edge_order,
    })
}

#[test]
fn source_evaluates_unmodified_fixed_singleton() {
    let reference = capture();
    let input = decode(&reference.fixed_input);
    let attempt = SourceStartup::run_seed(&input, 1, None, Cancellation::None, false).unwrap();
    attempt
        .arena
        .evaluate_source_seed_result(&input, Cancellation::None)
        .unwrap();
    assert_eq!(encode(&attempt.arena), reference.fixed_result.as_bytes());
}

#[test]
fn source_cloned_seed_input_owns_its_node_dimensions() {
    let reference = capture();
    let input = decode(&reference.input);
    let mut cloned = input
        .clone_source_view(input.root(), Some(Cancellation::None))
        .unwrap();
    cloned.ordered_graph.nodes[0].width += 1.0;
    let widths = [
        input.ordered_graph.nodes[0].width,
        cloned.ordered_graph.nodes[0].width,
    ];
    assert_eq!(widths, reference.clone_widths);
    assert_ne!(widths[0], widths[1]);
}

#[test]
fn source_running_a_seed_leaves_its_input_unchanged() {
    let reference = capture();
    let input = decode(&reference.input);
    let before = encode(&input);
    assert_eq!(before, reference.input.as_bytes());
    SourceStartup::run_seed(&input, 1, None, Cancellation::None, false).unwrap();
    assert_eq!(
        before == encode(&input),
        reference.completed_input_unchanged
    );

    let canceled = || Some(CancelReason::Cancelled);
    let result = SourceStartup::run_seed(&input, 1, None, Cancellation::Poll(&canceled), false);
    assert_eq!(
        matches!(result, Err(Error::Cancelled)),
        reference.canceled_run
    );
    assert_eq!(before == encode(&input), reference.canceled_input_unchanged);
}

#[test]
fn source_seed_result_commits_to_the_original_host_records() {
    let reference = capture();
    let mut host = transaction_host();
    let (input, edges) = host.bind_layout(Cancellation::None).unwrap();
    let bindings = SourceLayoutBindings::new(&host.graph, &input.ordered_graph).unwrap();
    let attempt = SourceStartup::run_seed(&input, 1, None, Cancellation::None, false).unwrap();
    let scored = SourceSeed::evaluate(attempt, &input, Cancellation::None).unwrap();
    assert!(scored.score.area > 0.0);
    assert_eq!(scored.score.area, reference.area);
    let update = host
        .prepare_layout_patch(
            &bindings,
            &scored.candidate.workspace.arena,
            &scored.candidate.consumed_sequence_edges,
            edges,
            Cancellation::None,
        )
        .unwrap();
    let objects: Vec<_> = host.objects.iter().map(std::ptr::from_ref).collect();
    let edges: Vec<_> = host.edges.iter().map(std::ptr::from_ref).collect();
    host.apply_layout_attempt(Ok(update), Cancellation::None)
        .unwrap();
    assert_eq!(
        host.objects.iter().map(std::ptr::from_ref).eq(objects),
        reference.object_identities_kept
    );
    assert_eq!(
        host.edges.iter().map(std::ptr::from_ref).eq(edges),
        reference.edge_identities_kept
    );
    assert_eq!(host.edge_order, Some(vec![Some(0)]));
    let boxes: Vec<_> = (0..host.objects.len())
        .map(|slot| {
            let object = host.object_layout(slot).unwrap();
            let [x, y] = object.top_left.unwrap();
            let [w, h] = object.size.unwrap();
            [x, y, w, h]
        })
        .collect();
    let route: Vec<_> = host
        .edge_route(0)
        .unwrap()
        .points
        .into_iter()
        .map(|point| {
            let point = point.unwrap();
            [point.x, point.y]
        })
        .collect();
    assert_eq!(boxes, reference.objects);
    assert_eq!(route, reference.route);
}

#[test]
fn source_canceled_seed_application_preserves_the_host() {
    let reference = capture();
    let mut host = transaction_host();
    let (input, edges) = host.bind_layout(Cancellation::None).unwrap();
    let bindings = SourceLayoutBindings::new(&host.graph, &input.ordered_graph).unwrap();
    let attempt = SourceStartup::run_seed(&input, 1, None, Cancellation::None, false).unwrap();
    let scored = SourceSeed::evaluate(attempt, &input, Cancellation::None).unwrap();
    let update = host
        .prepare_layout_patch(
            &bindings,
            &scored.candidate.workspace.arena,
            &scored.candidate.consumed_sequence_edges,
            edges,
            Cancellation::None,
        )
        .unwrap();
    let before = host_values(&host);
    let objects = host.objects.as_ptr();
    let edges = host.edges.as_ptr();
    let route = host.edges[0].authored_storage_identity();
    let canceled = || Some(CancelReason::Cancelled);
    let result = host.apply_layout_attempt(Ok(update), Cancellation::Poll(&canceled));
    assert_eq!(
        matches!(result, Err(Error::Cancelled)),
        reference.canceled_apply
    );
    assert_eq!(host_values(&host), before);
    assert_eq!(host.objects.as_ptr(), objects);
    assert_eq!(host.edges.as_ptr(), edges);
    assert_eq!(host.edges[0].authored_storage_identity(), route);
}
