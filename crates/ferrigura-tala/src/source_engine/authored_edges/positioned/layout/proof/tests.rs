// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/transaction_test.go.

use std::collections::HashSet;

use super::*;
use crate::limits::Cancellation;
use crate::source_engine::SourceNodeGeometry;
use crate::source_engine::projection::SourceLayoutBindings;
use crate::{NodeGeometry, Point};

#[derive(Deserialize)]
struct GoCase {
    name: String,
    scenario: AuthoredLayoutScenario,
    expected: AuthoredLayoutObservation,
}

fn load(name: &str) -> GoCase {
    let cases: Vec<GoCase> = serde_json::from_str(include_str!("../pinned-cases.json")).unwrap();
    cases.into_iter().find(|case| case.name == name).unwrap()
}

#[test]
fn authored_layout_preserves_host_identity_and_attaches_the_generated_lifeline() {
    let case = load("TestSuccessfulLayoutPreservesD2Identity");
    assert_eq!(observe(case.scenario).unwrap(), case.expected);
}

#[test]
fn authored_layout_commits_the_exact_objects_after_an_fnv_collision() {
    let case = load("TestLayoutAppliesGraphsWithObjectHashCollisions");
    let (arena, _) = case.scenario.input.bind_layout(Cancellation::None).unwrap();
    let ids = arena
        .ordered_graph
        .nodes
        .iter()
        .map(|node| (node.absolute_id.as_str(), node.id))
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [("costarring", 4_294_967_296), ("liquid", 4_294_967_297)]
    );
    assert_eq!(observe(case.scenario).unwrap(), case.expected);
}

#[test]
fn authored_empty_layout_commits_a_nil_edge_inventory() {
    let case = load("TestLayoutPatchPreservesNilEdgeSlice");
    assert!(
        case.scenario
            .input
            .edge_order
            .as_ref()
            .is_some_and(Vec::is_empty)
    );
    let output = observe(case.scenario).unwrap();
    assert_eq!(output, case.expected);
    assert_eq!(output.edge_order, None);
}

#[test]
fn authored_object_layout_patch_keeps_an_existing_font_scalar() {
    let case = load("font/explicit-and-missing");
    assert_eq!(
        observe(load("font/explicit-and-missing").scenario).unwrap(),
        case.expected
    );
    let mut input = case.scenario.input;
    for object in &mut input.objects {
        let geometry = object.geometry.as_mut().unwrap();
        let original = geometry.font_scalar_identity();
        let update = geometry.prepare_layout_update(SourceNodeGeometry {
            geometry: NodeGeometry {
                id: object.id.clone(),
                x: 300.0,
                y: 200.0,
                width: 120.0,
                height: 80.0,
            },
            caption: None,
            icon_position: None,
            font_size: Some(18),
        });
        geometry.apply_layout_update(update);
        let actual = geometry.authored_layout_state();
        assert_eq!(actual.font_size.as_deref(), Some("18"));
        assert!(actual.layout_font_size);
        assert!(geometry.font_scalar_identity().is_some());
        if original.is_some() {
            assert_eq!(geometry.font_scalar_identity(), original);
        }
        let layout_owned = geometry.font_scalar_identity();
        let changed = geometry.prepare_layout_update(SourceNodeGeometry {
            geometry: NodeGeometry {
                id: object.id.clone(),
                x: 300.0,
                y: 200.0,
                width: 120.0,
                height: 80.0,
            },
            caption: None,
            icon_position: None,
            font_size: Some(20),
        });
        geometry.apply_layout_update(changed);
        assert_ne!(geometry.font_scalar_identity(), layout_owned);
        assert_eq!(
            geometry.authored_layout_state().font_size.as_deref(),
            Some("20")
        );
    }
}

#[test]
fn authored_layout_patch_rejects_an_unpositioned_extra_node() {
    let case = load("TestLayoutPatchPreservesNilEdgeSlice");
    let input = case.scenario.input;
    let (arena, edges) = input.bind_layout(Cancellation::None).unwrap();
    let bindings = SourceLayoutBindings::new(&input.graph, &arena.ordered_graph).unwrap();
    let (mut extra_node_result, _) = load("TestLayoutAppliesGraphsWithObjectHashCollisions")
        .scenario
        .input
        .bind_layout(Cancellation::None)
        .unwrap();
    let root = extra_node_result.root();
    extra_node_result.view_mut(root).nodes.truncate(1);
    extra_node_result.ordered_graph.nodes[0].id = 42;
    extra_node_result.view_mut(root).edges.clear();
    assert!(matches!(
        input.prepare_layout_patch(
            &bindings,
            &extra_node_result,
            &HashSet::new(),
            edges,
            Cancellation::None
        ),
        Err(Error::InvalidGraph)
    ));
    let (_, edges) = input.bind_layout(Cancellation::None).unwrap();
    extra_node_result.node_state[0].top_left = Some(Point { x: 0.0, y: 0.0 });
    assert!(
        input
            .prepare_layout_patch(
                &bindings,
                &extra_node_result,
                &HashSet::new(),
                edges,
                Cancellation::None
            )
            .is_ok()
    );
}

#[test]
fn fixed_tree_join_places_all_sources_upstream() {
    #[derive(Deserialize)]
    struct TreeJoin {
        name: String,
        scenario: AuthoredLayoutScenario,
        boxes: Vec<[f64; 4]>,
        routes: Vec<Vec<[f64; 2]>>,
    }

    let cases: Vec<TreeJoin> =
        serde_json::from_str(include_str!("../fixed-tree-joins.json")).unwrap();
    assert_eq!(cases.len(), 4);
    for case in cases {
        let observation = observe(case.scenario).unwrap();
        let boxes: Vec<_> = observation
            .objects
            .iter()
            .map(|object| {
                let [x, y] = object.top_left.unwrap();
                let [width, height] = object.size.unwrap();
                [x, y, width, height]
            })
            .collect();
        let routes: Vec<Vec<_>> = observation
            .edges
            .iter()
            .map(|edge| {
                edge.points
                    .iter()
                    .map(|point| {
                        let point = point.unwrap();
                        [point.x, point.y]
                    })
                    .collect()
            })
            .collect();
        assert_eq!(boxes[0][..2], [400.0, 400.0], "{}", case.name);
        assert_eq!(boxes, case.boxes, "{}", case.name);
        assert_eq!(routes, case.routes, "{}", case.name);
    }
}

#[test]
fn authored_layout_failures_leave_every_host_record_unchanged() {
    use crate::seed_selection::PlanError;
    let mut input = load("TestSuccessfulLayoutPreservesD2Identity")
        .scenario
        .input;
    let objects: Vec<_> = (0..input.objects.len())
        .map(|slot| input.object_layout(slot))
        .collect();
    let edges: Vec<_> = input
        .edges
        .iter()
        .map(AuthoredEdge::source_route_state)
        .collect();
    let storage: Vec<_> = input
        .edges
        .iter()
        .map(AuthoredEdge::authored_storage_identity)
        .collect();
    let old_order = input.edge_order.clone();
    assert_eq!(
        input.layout(Some(&serde_json::json!([])), &Options::default(), || false),
        Err(Error::InvalidOptions(PlanError::EmptySeeds))
    );
    // An empty (failed) evaluated seed cannot construct a native LayoutUpdate.
    assert_eq!(
        input.apply_layout_attempt(Err(Error::InvalidGraph), Cancellation::None),
        Err(Error::InvalidGraph)
    );
    for (slot, object) in objects.into_iter().enumerate() {
        assert_eq!(input.object_layout(slot), object);
    }
    for ((edge, original), identity) in input.edges.iter().zip(edges).zip(storage) {
        assert_eq!(edge.source_route_state(), original);
        assert_eq!(edge.authored_storage_identity(), identity);
    }
    assert_eq!(input.edge_order, old_order);
}

#[test]
fn authored_layout_and_route_commit_check_both_context_signals() {
    use crate::limits::CancelReason;
    use crate::seed_selection::SeedPlan;
    use crate::source_engine::authored_edges::positioned::RoutePatch;

    let scenario = load("TestSuccessfulLayoutPreservesD2Identity").scenario;
    let plan = SeedPlan::new(None, Some(&[1]), 1).unwrap();
    let mut input = scenario.input;
    let original = input.object_layout(0).unwrap();
    for reason in [CancelReason::Cancelled, CancelReason::DeadlineExceeded] {
        let cancelled = || Some(reason);
        let cancellation = Cancellation::Poll(&cancelled);
        let update = input
            .layout_update(&plan, || false, Cancellation::None)
            .unwrap();
        assert_eq!(
            update.commit(&mut input, cancellation),
            Err(Error::Cancelled)
        );
        assert_eq!(input.object_layout(0).unwrap(), original);

        let point = Point { x: 900.0, y: 700.0 };
        let route_before = input.edge_route(0).unwrap();
        let route = RoutePatch::prepare(
            vec![0, 1],
            vec![crate::positioned_routes::RouteUpdate {
                slot: 0,
                points: vec![point, Point { x: 940.0, y: 700.0 }],
                label: None,
                is_curve: false,
            }],
            &std::collections::HashMap::new(),
            Cancellation::None,
        )
        .unwrap();
        assert_eq!(
            route.commit(&mut input, cancellation),
            Err(Error::Cancelled)
        );
        assert_eq!(input.edge_route(0).unwrap(), route_before);
    }
    let update = input
        .layout_update(&plan, || false, Cancellation::None)
        .unwrap();
    update.commit(&mut input, Cancellation::None).unwrap();
    assert_ne!(input.object_layout(0).unwrap(), original);
}

#[test]
fn authored_layout_commits_only_the_nonconsumed_handles_in_source_order() {
    use serde_json::{Value, json};
    let cases: Vec<Value> = serde_json::from_str(include_str!("../pinned-cases.json")).unwrap();
    let mut input = cases
        .into_iter()
        .find(|case| case["name"] == "TestLayoutAppliesGraphsWithObjectHashCollisions")
        .unwrap()["scenario"]["input"]
        .take();
    for handle in 1..=2 {
        let mut edge = input["edges"][0].clone();
        edge["index"] = json!(handle);
        let y = 50 + 10 * handle;
        edge["route"] = json!([[110, y], [250, y]]);
        input["edges"].as_array_mut().unwrap().push(edge);
        let mut scaffold = input["graph"]["edges"][0].clone();
        scaffold["id"] = json!(handle.to_string());
        input["graph"]["edges"]
            .as_array_mut()
            .unwrap()
            .push(scaffold);
        input["edgeOrder"]
            .as_array_mut()
            .unwrap()
            .push(json!(handle));
    }
    let mut input: AuthoredPositionedGraph = serde_json::from_value(input).unwrap();
    let original: Vec<_> = input.edges.iter().map(std::ptr::from_ref).collect();
    let consumed_storage = input.edges[1].authored_storage_identity();
    let (mut arena, edges) = input.bind_layout(Cancellation::None).unwrap();
    let bindings = SourceLayoutBindings::new(&input.graph, &arena.ordered_graph).unwrap();
    let root = arena.root();
    let consumed = HashSet::from([arena.ordered_graph.edges[1].id]);
    arena.view_mut(root).edges.retain(|&edge| edge != 1);
    for (index, node) in arena.node_state.iter_mut().enumerate() {
        let x = [10.0, 250.0][index];
        node.top_left = Some(Point { x, y: 20.0 });
    }
    arena.edge_routes.insert(
        0,
        vec![Point { x: 110.0, y: 50.0 }, Point { x: 250.0, y: 50.0 }],
    );
    arena.edge_routes.insert(
        2,
        vec![Point { x: 110.0, y: 70.0 }, Point { x: 250.0, y: 70.0 }],
    );
    let patch = input
        .prepare_layout_patch(&bindings, &arena, &consumed, edges, Cancellation::None)
        .unwrap();
    patch.commit(&mut input, Cancellation::None).unwrap();

    assert_eq!(
        input.edge_order.as_deref(),
        Some([Some(0), Some(2)].as_slice())
    );
    assert_eq!(
        input
            .graph
            .edges
            .iter()
            .map(|edge| edge.id.as_str())
            .collect::<Vec<_>>(),
        ["0", "2"]
    );
    assert_eq!(
        input
            .edges
            .iter()
            .map(std::ptr::from_ref)
            .collect::<Vec<_>>(),
        original
    );
    assert_eq!(input.edges[1].authored_storage_identity(), consumed_storage);
    assert_eq!(
        input.route_selected(&[1], Cancellation::None),
        Err(Error::InvalidGraph)
    );
    input.route_selected(&[0, 2], Cancellation::None).unwrap();
}
