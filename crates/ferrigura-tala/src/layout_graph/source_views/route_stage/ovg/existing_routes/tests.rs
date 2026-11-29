// SPDX-License-Identifier: MPL-2.0

use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::route_stage::ovg::OvgBuildLimits;
use crate::limits::Cancellation;

#[derive(Deserialize)]
struct Fixture {
    name: String,
    graph: TreePreprocessInput,
    selected: HashSet<usize>,
    curves: Vec<usize>,
}

fn observe(case: Fixture) -> Value {
    let mut arena = source_fixture(&case.graph).unwrap();
    for edge in case.curves {
        arena.ordered_graph.edges[edge].is_curve = true;
    }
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
    let mut routes = Vec::new();
    let before = arena
        .edge_routes
        .iter()
        .map(|(&edge, points)| (edge, points.as_ptr(), points.clone()))
        .collect::<Vec<_>>();
    arena
        .add_source_authoritative_routes(
            view,
            &case.selected,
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
        let path=route.vertices.iter().map(|slot| vertex(slot.unwrap())).collect::<Vec<_>>();
        json!({"edge":arena.ordered_graph.edges[route.edge].id,"ports":route.ports.map(bits),"path":path})
    }).collect::<Vec<_>>();
    let work: [u64; 4] = std::array::from_fn(|index| work.usage()[index] - base_work[index]);
    json!({"name":case.name,"addedVertices":added_vertices,"addedLinks":added_links,"existing":existing,"work":work})
}

#[test]
fn source_authoritative_routes_match_pinned_go() {
    let Some(path) = std::env::var_os("TALA_SOURCE_AUTHORITATIVE_CASES") else {
        return;
    };
    let input = std::fs::read(path).unwrap();
    for case in serde_json::from_slice::<Vec<Fixture>>(&input).unwrap() {
        println!(
            "TALA_SOURCE_AUTHORITATIVE_ROUTES_EXPECTED {}",
            observe(case)
        );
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
    assert_eq!(observe(case.input), case.expected);
}
