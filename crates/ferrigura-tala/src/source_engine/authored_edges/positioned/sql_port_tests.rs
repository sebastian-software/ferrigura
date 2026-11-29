// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/sql_table_ports_test.go.

use serde_json::Value;

use super::*;
use crate::Options;
use crate::layout_graph::AuthoredObjectState;

#[derive(Deserialize)]
struct GoCase {
    name: String,
    mode: String,
    scenario: Value,
    expected: GoResult,
}

#[derive(Deserialize)]
struct GoResult {
    objects: Option<Vec<AuthoredObjectState>>,
    edges: Vec<AuthoredRouteState>,
    preserved: Option<Vec<bool>>,
}

fn cases(name: &str) -> Vec<GoCase> {
    let rows: Vec<GoCase> = serde_json::from_str(include_str!("sql-port-cases.json")).unwrap();
    rows.into_iter()
        .filter(|row| row.name.starts_with(name))
        .collect()
}

impl GoCase {
    fn parse_input(&self) -> AuthoredPositionedGraph {
        serde_json::from_value(self.scenario["input"].clone()).unwrap()
    }

    fn apply(&self, graph: &mut AuthoredPositionedGraph) {
        let before: Vec<_> = graph
            .edges
            .iter()
            .map(AuthoredEdge::authored_storage_identity)
            .collect();
        match self.mode.as_str() {
            "layout" => graph
                .layout(
                    None,
                    &Options {
                        seeds: serde_json::from_value(self.scenario["seeds"].clone()).unwrap(),
                        ..Options::default()
                    },
                    || false,
                )
                .unwrap(),
            "positioned" => {
                let selected: Vec<usize> =
                    serde_json::from_value(self.scenario["requested"].clone()).unwrap();
                graph.route_selected(&selected, Cancellation::None).unwrap();
            }
            mode => panic!("unknown SQL fixture operation {mode}"),
        }
        let edges: Vec<_> = graph
            .edges
            .iter()
            .map(AuthoredEdge::source_route_state)
            .collect();
        assert_eq!(edges, self.expected.edges, "{}", self.name);
        if let Some(expected) = &self.expected.objects {
            let objects: Vec<_> = (0..graph.objects.len())
                .map(|slot| graph.object_layout(slot).unwrap())
                .collect();
            assert_eq!(&objects, expected, "{}", self.name);
        }
        if let Some(expected) = &self.expected.preserved {
            let preserved: Vec<_> = graph
                .edges
                .iter()
                .zip(before)
                .map(|(edge, prior)| edge.authored_storage_identity() == prior)
                .collect();
            assert_eq!(&preserved, expected, "{}", self.name);
        }
    }
}

#[test]
fn authored_sql_table_row_ports_match_plain_endpoints() {
    let rows = cases("TestSQLTableRowPortsWithPlainEndpoint/");
    assert_eq!(rows.len(), 8);
    for row in rows {
        let mut graph = row.parse_input();
        row.apply(&mut graph);
        let route = graph.edge_route(0).unwrap();
        let end = usize::from(route.columns[0].is_none());
        assert_eq!(route.columns[end], Some(2));
        let endpoint = if end == 0 {
            route.points.first()
        } else {
            route.points.last()
        };
        let endpoint = endpoint.unwrap().unwrap();
        let table = graph.object_layout(0).unwrap();
        let [x, y] = table.top_left.unwrap();
        let [width, height] = table.size.unwrap();
        assert_eq!(endpoint.x, x + width);
        assert_eq!(endpoint.y, y + (height / 4.0 * 3.5).round());
    }
}

#[test]
fn authored_partial_sql_loop_keeps_frozen_lane_and_stable_selection() {
    let rows = cases("TestPartialSQLLoopReroutingRespectsFrozenLanes/");
    let [layout, first, moved, repeat]: [_; 4] =
        rows.try_into().ok().expect("four SQL lane states");
    let mut graph = layout.parse_input();
    layout.apply(&mut graph);
    let lane = |graph: &AuthoredPositionedGraph| {
        let selected = graph.edge_route(0).unwrap();
        assert_eq!(selected.points.len(), 4);
        let middle = selected.points[1].unwrap().x;
        assert_eq!(selected.points[2].unwrap().x, middle);
        middle
    };
    let original = lane(&graph);
    first.apply(&mut graph);
    assert_eq!(lane(&graph), original);

    // The pinned caller supplies a retained route from a different renderer.
    // Its measured path already occupies the original selected lane here.
    let mut graph = moved.parse_input();
    let retained = graph.edge_route(1).unwrap();
    assert_eq!(retained.points[1].unwrap().x, original);
    assert_eq!(retained.points[2].unwrap().x, original);
    let backing = graph.edges[1].authored_storage_identity();
    moved.apply(&mut graph);
    let displaced = lane(&graph);
    assert!((displaced - original).abs() >= 30.0);
    repeat.apply(&mut graph);
    assert_eq!(lane(&graph), displaced);
    assert_eq!(graph.edge_route(1).unwrap(), retained);
    assert_eq!(graph.edges[1].authored_storage_identity(), backing);
}

#[test]
fn authored_sql_row_bindings_survive_layout_and_rerouting() {
    let rows = cases("TestSQLRowBindingsSurviveRouting/");
    assert_eq!(rows.len(), 13);
    let mut current = None;
    for row in rows {
        if row.mode == "layout" {
            current = Some(row.parse_input());
        }
        let graph = current.as_mut().expect("default layout precedes rerouting");
        row.apply(graph);
        for (slot, raw) in row.scenario["input"]["edges"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let route = graph.edge_route(slot).unwrap();
            assert!(route.points.len() >= 2);
            let endpoints = [route.points.first().unwrap(), route.points.last().unwrap()];
            assert_ne!(endpoints[0], endpoints[1], "{}", row.name);
            let authored: [Option<i64>; 2] =
                serde_json::from_value(raw["columns"].clone()).unwrap();
            assert_eq!(route.columns, authored, "{}", row.name);
            for side in 0..2 {
                let Some(column) = authored[side] else {
                    continue;
                };
                let name = ["from", "to"][side];
                let node = usize::try_from(raw[name]["slot"].as_u64().unwrap()).unwrap();
                let table = graph.object_layout(node).unwrap();
                let [x, y] = table.top_left.unwrap();
                let [width, height] = table.size.unwrap();
                let rows = row.scenario["input"]["objects"][node]["geometry"]["sqlColumns"]
                    .as_u64()
                    .unwrap() as f64;
                let endpoint = endpoints[side].unwrap();
                let row_height = height / (rows + 1.0);
                assert_eq!(endpoint.y, y + (row_height * (column as f64 + 1.5)).round());
                assert!(endpoint.x == x || endpoint.x == x + width, "{}", row.name);
            }
        }
    }
}
