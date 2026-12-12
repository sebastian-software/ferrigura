// SPDX-License-Identifier: MPL-2.0

use serde::Deserialize;

use super::*;
use crate::Point;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::route_stage::ovg::OvgBuildLimits;
use crate::limits::Cancellation;
use crate::node_shape::D2ShapeKind;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    name: String,
    graph: TreePreprocessInput,
    shape: Vec<(usize, String)>,
    nearby: Vec<usize>,
    work_limit: u64,
    work: [u64; 4],
    points: Vec<String>,
    edges: Vec<String>,
    status: String,
}

#[test]
#[ignore = "parity: needs TALA_SOURCE_OVG_BUILD_CASES from the pinned Go oracle"]
fn complete_source_ovg_matches_pinned_go() {
    let path =
        std::env::var_os("TALA_SOURCE_OVG_BUILD_CASES").expect("set TALA_SOURCE_OVG_BUILD_CASES");
    let input = std::fs::read(path).unwrap();
    let cases: Vec<Fixture> = serde_json::from_slice(&input).unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let mut arena = source_fixture(&case.graph).unwrap();
        for (node, shape) in case.shape {
            arena.node_state[node].source_shape = D2ShapeKind::from_type_name(&shape);
        }
        let view = arena.root();
        let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
        let mut limits = OvgBuildLimits::default();
        if case.work_limit != 0 {
            limits.work = case.work_limit;
        }
        let mut work = SourceOvgBuild::new(Cancellation::None, limits, &stage).unwrap();
        let result = arena.build_source_ovg(view, &case.nearby, &mut work, &mut stage);
        if case.status == "work-limit" {
            assert!(matches!(result, Err(Error::WorkLimit)), "{}", case.name);
        } else {
            let graph = result.unwrap_or_else(|err| panic!("{}: {err}", case.name));
            let mut points: Vec<_> = graph
                .active
                .iter()
                .map(|&node| point(graph.vertices[node].point))
                .collect();
            points.sort_unstable();
            let mut edges: Vec<_> = graph
                .edges
                .iter()
                .map(|edge| {
                    let [from, to] = edge.ends.map(|node| point(graph.vertices[node].point));
                    format!("{from}>{to}:{:016x}", edge.distance.to_bits())
                })
                .collect();
            edges.sort_unstable();
            assert_eq!(
                points.len(),
                case.points.len(),
                "{}: vertex count",
                case.name
            );
            assert_eq!(edges.len(), case.edges.len(), "{}: edge count", case.name);
            for (rust, go) in points.iter().zip(&case.points) {
                assert_eq!(rust, go, "{}: vertex coordinate bits", case.name);
            }
            for (rust, go) in edges.iter().zip(&case.edges) {
                assert_eq!(rust, go, "{}: edge coordinate and distance bits", case.name);
            }
        }
        assert_eq!(work.usage(), case.work, "{}: resource counters", case.name);
        assert_eq!(stage.used(), work.usage()[3], "{}: charged work", case.name);
    }
    println!("verified complete Go visibility graph cases");
}

fn point(point: Point) -> String {
    format!("{:016x},{:016x}", point.x.to_bits(), point.y.to_bits())
}
