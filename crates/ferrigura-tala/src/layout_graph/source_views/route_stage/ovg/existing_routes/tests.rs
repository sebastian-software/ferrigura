// SPDX-License-Identifier: MPL-2.0

use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::route_stage::ovg::OvgBuildLimits;
use crate::layout_graph::{Label, source_views::EdgeLabelState};
use crate::limits::Cancellation;
use crate::route_output::Anchor;

#[derive(Deserialize)]
struct Fixture {
    name: String,
    graph: TreePreprocessInput,
    selected: Vec<usize>,
    columns: FastHashMap<usize, [Option<usize>; 2]>,
    #[serde(rename = "tableColumns")]
    table_columns: usize,
    #[serde(rename = "splitCorners")]
    split_corners: Option<Vec<usize>>,
    curves: Vec<usize>,
    #[serde(default)]
    captions: Vec<Caption>,
    #[serde(default, rename = "edgeCaptions")]
    edge_captions: Vec<EdgeCaption>,
}

#[derive(Deserialize)]
struct Caption {
    node: usize,
    position: i8,
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
struct EdgeCaption {
    edge: usize,
    position: i8,
    width: f64,
    height: f64,
}

const ANCHORS: [(i8, Anchor); 12] = [
    (1, Anchor::OutsideTopLeft),
    (2, Anchor::OutsideTopCenter),
    (3, Anchor::OutsideTopRight),
    (10, Anchor::OutsideBottomLeft),
    (11, Anchor::OutsideBottomCenter),
    (12, Anchor::OutsideBottomRight),
    (16, Anchor::InsideMiddleLeft),
    (17, Anchor::InsideMiddleCenter),
    (18, Anchor::InsideMiddleRight),
    (34, Anchor::UnlockedTop),
    (35, Anchor::UnlockedMiddle),
    (36, Anchor::UnlockedBottom),
];

impl Fixture {
    fn arena(&self) -> GraphArena {
        let mut arena = source_fixture(&self.graph).unwrap();
        for &edge in &self.curves {
            arena.ordered_graph.edges[edge].is_curve = true;
        }
        for &node in self.split_corners.iter().flatten() {
            arena.node_state[node].separate_loop_corners = true;
        }
        if self.table_columns != 0 {
            arena.node_state[0].source_shape = Some(crate::node_shape::D2ShapeKind::Table);
            arena.node_state[0].table_columns = self.table_columns;
        }
        arena.edge_columns.clone_from(&self.columns);
        for &Caption {
            node,
            position,
            width,
            height,
        } in &self.captions
        {
            arena.ordered_graph.nodes[node].label = Some(Label {
                text: "caption".into(),
                width,
                height,
            });
            arena.set_decoration_positions(node, Some(position), None);
        }
        for &EdgeCaption {
            edge,
            position,
            width,
            height,
        } in &self.edge_captions
        {
            arena.ordered_graph.edges[edge].label = Some(Label {
                text: "edge".into(),
                width,
                height,
            });
            let anchor = ANCHORS
                .iter()
                .find(|&&(code, _)| code == position)
                .map(|&(_, anchor)| anchor);
            arena.edge_labels.insert(
                edge,
                EdgeLabelState {
                    anchor,
                    ..EdgeLabelState::default()
                },
            );
        }
        arena
    }
}

fn observe(case: &Fixture) -> Value {
    let mut arena = case.arena();
    let selected: FastHashSet<_> = case.selected.iter().copied().collect();
    let view = arena.root();
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut work =
        SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
    let mut ovg = arena
        .build_source_ovg(view, &[], &mut work, &mut stage)
        .unwrap();
    let base_work = work.usage();
    let base_vertices = ovg.active.len();
    let base_links = ovg.edges.len();

    let before = arena
        .edge_routes
        .iter()
        .filter(|(edge, _)| !selected.contains(edge))
        .map(|(&edge, points)| (edge, points.as_ptr(), points.clone()))
        .collect::<Vec<_>>();
    let (search, mut routes) = arena
        .seed_source_selected_loops(&case.selected, &selected, &ovg, &mut work, &mut stage)
        .unwrap();
    let search: Vec<_> = search
        .into_iter()
        .map(|edge| arena.ordered_graph.edges[edge].id)
        .collect();
    arena
        .add_source_authoritative_routes(
            view,
            &selected,
            &mut ovg,
            &mut routes,
            &mut work,
            &mut stage,
        )
        .unwrap();
    for (edge, ptr, points) in before {
        let path = &arena.edge_routes[&edge];
        assert_eq!(path.as_ptr(), ptr);
        assert_eq!(*path, points);
    }
    assert_eq!(stage.used(), work.usage()[3]);
    let bits = |point: Point| [point.x, point.y].map(|coord| format!("{:016x}", coord.to_bits()));
    let vertex = |slot: usize| json!({"index":ovg.states[slot].index,"point":bits(ovg.vertices[slot].point)});
    let added_vertices = ovg.active[base_vertices..]
        .iter()
        .copied()
        .map(vertex)
        .collect::<Vec<_>>();
    let added_links = ovg.edges[base_links..].iter().map(|edge| {
        json!({"ends":edge.ends.map(|slot| ovg.states[slot].index),"distance":format!("{:016x}",edge.distance.to_bits())})
    }).collect::<Vec<_>>();
    let existing = routes.iter().map(|route| {
        let path=route.vertices.iter().zip(&route.points).map(|(slot, &point)| {
            json!({"index":slot.map(|slot| ovg.states[slot].index),"point":bits(point)})
        }).collect::<Vec<_>>();
        json!({"edge":arena.ordered_graph.edges[route.edge].id,"ports":route.ports.map(bits),"path":path})
    }).collect::<Vec<_>>();
    let work: [u64; 4] = std::array::from_fn(|index| work.usage()[index] - base_work[index]);
    json!({"name":case.name,"addedVertices":added_vertices,"addedLinks":added_links,"existing":existing,"search":search,"work":work})
}

fn observe_routes(case: &Fixture) -> Value {
    let mut arena = case.arena();
    let view = arena.root();
    let selected: FastHashSet<_> = case.selected.iter().copied().collect();
    let result = arena
        .route_source_additional_edges(
            view,
            &case.selected,
            &selected,
            OvgBuildLimits::default(),
            Cancellation::None,
        )
        .unwrap_or_else(|error| panic!("{}: {error}", case.name))
        .selection;
    let bits = |number: f64| format!("{:016x}", number.to_bits());
    let edges = arena
        .view(view)
        .edges
        .iter()
        .map(|&edge| {
            let record = &arena.ordered_graph.edges[edge];
            let points = arena
                .port_path(edge)
                .iter()
                .map(|point| [bits(point.x), bits(point.y)])
                .collect::<Vec<_>>();
            json!({"id":record.id,"curve":record.is_curve,"points":points})
        })
        .collect::<Vec<_>>();
    json!({"name":case.name,"flavor":result.flavor.unwrap().as_go_str(),"distance":bits(result.distance.unwrap()),"edges":edges})
}

fn observe_standalone(case: &Fixture, limit: bool) -> Value {
    let mut arena = case.arena();
    let view = arena.root();
    arena.view_mut(view).cell_size = 123.0;
    let before: FastHashMap<_, _> = arena
        .edge_routes
        .iter()
        .map(|(&edge, route)| (edge, route.as_ptr()))
        .collect();
    let result = if limit {
        let caps = OvgBuildLimits {
            candidates: 1,
            ..OvgBuildLimits::default()
        };
        arena.route_source_positioned_edges_with_limits(
            view,
            &case.selected,
            caps,
            super::super::super::MAX_ROUTE_STAGE_WORK,
            Cancellation::None,
        )
    } else {
        arena.route_source_positioned_edges_with_limits(
            view,
            &case.selected,
            OvgBuildLimits::default(),
            super::super::super::MAX_ROUTE_STAGE_WORK,
            Cancellation::None,
        )
    };
    let status = match result {
        Ok(()) => "ok",
        Err(Error::WorkLimit) if limit => "ovg-limit",
        Err(error) => panic!("{}: {error}", case.name),
    };
    let bits = |number: f64| format!("{:016x}", number.to_bits());
    let edges=arena.view(view).edges.iter().map(|&edge| {
        let record=&arena.ordered_graph.edges[edge];
        let route=arena.edge_routes.get(&edge);
        let points=route.into_iter().flatten().map(|point|[bits(point.x),bits(point.y)]).collect::<Vec<_>>();
        let state=arena.edge_labels.get(&edge).copied().unwrap_or_default();
        let code=state.anchor.and_then(|anchor| ANCHORS.iter().find(|&&(_,value)|value==anchor).map(|&(code,_)|code));
        json!({"id":record.id,"curve":record.is_curve,"points":points,"backingPreserved":route.map(|points| points.as_ptr())==before.get(&edge).copied(),"label":code,"percentage":bits(state.percentage)})
    }).collect::<Vec<_>>();
    let name = if limit {
        format!("{}/ovg-limit", case.name)
    } else {
        case.name.clone()
    };
    json!({"name":name,"status":status,"cell":bits(arena.view(view).cell_size),"edges":edges})
}

#[test]
#[ignore = "parity: needs TALA_SOURCE_AUTHORITATIVE_CASES from the pinned Go oracle"]
fn source_authoritative_routes_match_pinned_go() {
    let path = std::env::var_os("TALA_SOURCE_AUTHORITATIVE_CASES")
        .expect("set TALA_SOURCE_AUTHORITATIVE_CASES");
    let input = std::fs::read(path).unwrap();
    for case in serde_json::from_slice::<Vec<Fixture>>(&input).unwrap() {
        println!(
            "TALA_SOURCE_AUTHORITATIVE_ROUTES_EXPECTED {}",
            observe(&case)
        );
        println!(
            "TALA_SOURCE_SELECTED_ADDITIONAL_EXPECTED {}",
            observe_routes(&case)
        );
        println!(
            "TALA_SOURCE_STANDALONE_EXPECTED {}",
            observe_standalone(&case, false)
        );
        if case.name == "saved-sibling" {
            println!(
                "TALA_SOURCE_STANDALONE_EXPECTED {}",
                observe_standalone(&case, true)
            );
        }
    }
}

#[test]
fn source_authoritative_route_preserves_saved_sibling_while_indexing_its_full_path() {
    #[derive(Deserialize)]
    struct Case {
        input: Fixture,
        expected: Value,
    }
    // Stock Go routeAdditionalEdges with the pinned standalone sibling fixture.
    let case: Case = serde_json::from_str(include_str!("pinned-sibling.json")).unwrap();
    assert_eq!(observe(&case.input), case.expected);
}

#[test]
fn source_selected_table_loops_reserve_existing_lanes_and_keep_caller_order() {
    #[derive(Deserialize)]
    struct Case {
        input: Fixture,
        expected: Value,
    }
    let case: Case = serde_json::from_str(include_str!("pinned-table-loops.json")).unwrap();
    assert_eq!(observe(&case.input), case.expected);
}

mod injected_indices;
