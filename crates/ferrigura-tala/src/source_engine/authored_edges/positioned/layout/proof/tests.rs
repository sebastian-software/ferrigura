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
