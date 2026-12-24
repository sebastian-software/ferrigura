// SPDX-License-Identifier: MPL-2.0

use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    GraphArena, HierarchyId, RoutingHierarchy, SourceOvg, SourceOvgBuild, SourceRouteGuard,
};
use crate::fast_hash::FastHashMap;
use crate::layout_graph::Direction;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::HierarchyView;
use crate::layout_graph::source_views::route_stage::{
    ovg::OvgBuildLimits, tree_lane::TreeVisibility,
};
use crate::limits::Cancellation;
use crate::node_shape::D2ShapeKind;
use crate::{Error, Point};

#[derive(Deserialize)]
struct Fixture {
    graph: TreePreprocessInput,
    levels: FastHashMap<usize, usize>,
    directions: Vec<(Option<usize>, Direction)>,
    shapes: Vec<(usize, String, usize)>,
    loops: Vec<(usize, [f64; 4])>,
    #[serde(default)]
    limit: Option<u64>,
}

impl Fixture {
    fn arena(&self) -> GraphArena {
        let mut arena = source_fixture(&self.graph).unwrap();
        let view = arena.root();
        arena.hierarchy_records.push(HierarchyView {
            levels: self.levels.clone(),
            level_count: self.levels.values().max().unwrap() + 1,
        });
        for &node in self.levels.keys() {
            arena.node_state[node].hierarchy = Some(HierarchyId(0));
        }
        arena
            .directions_mut(view)
            .extend(self.directions.iter().copied());
        for (node, shape, columns) in &self.shapes {
            arena.node_state[*node].source_shape = D2ShapeKind::from_type_name(shape);
            arena.node_state[*node].table_columns = *columns;
        }
        for &(node, offsets) in &self.loops {
            arena.node_state[node].loop_offsets = Some(offsets);
        }
        arena
    }
}

fn run(arena: &mut GraphArena, limits: OvgBuildLimits) -> (Result<SourceOvg, Error>, [u64; 4]) {
    let view = arena.root();
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut work = SourceOvgBuild::new(Cancellation::None, limits, &stage).unwrap();
    let result = arena.build_source_hierarchy_ovg(
        view,
        RoutingHierarchy::Whole(HierarchyId(0)),
        &mut work,
        &mut stage,
    );
    (result, work.usage())
}

fn node(id: i64, parent: Option<i64>, [x, y]: [f64; 2], [width, height]: [f64; 2]) -> Value {
    json!({
        "id": id, "parent": parent, "topLeft": {"x": x, "y": y}, "width": width, "height": height,
        "fixed": false, "isContainer": false, "table": false, "forceHierarchy": false,
        "active": true, "ownsGraph": true, "nears": []
    })
}

fn fixture(
    nodes: Vec<Value>,
    edges: Value,
    containers: Value,
    levels: Value,
    direction: Direction,
    shapes: Value,
) -> Fixture {
    serde_json::from_value(json!({
        "graph": {
            "nodes": nodes, "edges": edges, "containers": containers, "sequences": [],
            "rootHierarchy": false, "extractOnly": false
        },
        "levels": levels, "directions": [[null, direction]], "shapes": shapes, "loops": []
    }))
    .unwrap()
}

#[test]
fn hierarchy_ovg_lanes_use_outer_rank_direction() {
    for direction in [
        Direction::Right,
        Direction::Left,
        Direction::Top,
        Direction::Bottom,
    ] {
        let horizontal = matches!(direction, Direction::Right | Direction::Left);
        let (mut start, mut frame) = (
            [0.0, 0.0],
            if horizontal {
                [238.0, 0.0]
            } else {
                [0.0, 238.0]
            },
        );
        if matches!(direction, Direction::Left | Direction::Top) {
            std::mem::swap(&mut start, &mut frame);
        }
        let child = [frame[0] + 10.0, frame[1] + 10.0];
        let fixture = fixture(
            vec![
                node(2, None, start, [40.0, 40.0]),
                node(3, None, frame, [40.0, 40.0]),
                node(1, Some(3), child, [20.0, 20.0]),
            ],
            json!([{"id": 1,"from": 2,"to": 1,"arrows": ["",""]}]),
            json!([[null, [2, 3]], [3, [1]]]),
            json!({"0":0,"1":1,"2":1}),
            direction,
            if horizontal {
                json!([])
            } else {
                json!([[2, "Table", 1]])
            },
        );
        let mut arena = fixture.arena();
        arena.node_state[1].is_container = true;
        let (result, _) = run(&mut arena, OvgBuildLimits::default());
        let ovg = result.unwrap();
        let want = if horizontal {
            Point { x: 139.0, y: 20.0 }
        } else {
            Point { x: 20.0, y: 139.0 }
        };
        assert!(ovg.vertex_at(want).is_some(), "{direction:?} {want:?}");
    }
}

#[test]
fn hierarchy_ovg_mirror_transforms_shared_ports_once() {
    for direction in [Direction::Top, Direction::Left] {
        let mut arena = fixture(
            vec![
                node(1, None, [0.0, 0.0], [100.0, 100.0]),
                node(2, None, [100.0, 0.0], [100.0, 100.0]),
            ],
            json!([]),
            json!([]),
            json!({"0":0,"1":0}),
            direction,
            json!([]),
        )
        .arena();
        let (result, _) = run(&mut arena, OvgBuildLimits::default());
        let ovg = result.unwrap();
        let mut shared = 0;
        for &left_slot in ovg.ports(0) {
            let point = ovg.point(left_slot);
            assert!(on_box(point, 0.0));
            for &right_slot in ovg.ports(1) {
                if point != ovg.point(right_slot) {
                    continue;
                }
                shared += 1;
                assert_eq!(left_slot, right_slot);
                assert!(on_box(point, 100.0));
                for (node, sides) in [(0, 8), (1, 2)] {
                    assert!(
                        ovg.vertices[left_slot]
                            .owners
                            .iter()
                            .any(|owner| owner.node == node && owner.sides & sides != 0)
                    );
                }
            }
        }
        assert!(shared > 0);
        for &slot in &ovg.active {
            assert_eq!(ovg.vertex_at(ovg.point(slot)), Some(slot));
        }
    }
}

fn on_box(Point { x, y }: Point, left: f64) -> bool {
    ((0.0..=100.0).contains(&y) && (x == left || x == left + 100.0))
        || ((left..=left + 100.0).contains(&x) && (y == 0.0 || y == 100.0))
}

#[test]
fn hierarchy_ovg_work_limit_stops_after_real_construction() {
    let fixture = fixture(
        vec![
            node(1, None, [0.0, 0.0], [80.0, 60.0]),
            node(2, None, [0.0, 160.0], [80.0, 60.0]),
        ],
        json!([{"id": 1,"from": 1,"to": 2,"arrows": ["",""]}]),
        json!([]),
        json!({"0":0,"1":1}),
        Direction::Bottom,
        json!([]),
    );
    let (baseline, [_, nodes, _, work]) = run(&mut fixture.arena(), OvgBuildLimits::default());
    assert!(baseline.is_ok() && nodes > 0 && work >= 4);
    let limits = OvgBuildLimits {
        work: work / 2,
        ..OvgBuildLimits::default()
    };
    let (limited, [_, nodes, _, work]) = run(&mut fixture.arena(), limits);
    assert!(matches!(limited, Err(Error::WorkLimit)) && nodes > 0 && work > 0);
}

#[test]
#[ignore = "parity: needs TALA_SOURCE_OVG_HIERARCHY_BUILD_INPUTS from the pinned Go oracle"]
fn source_ovg_hierarchy_build_matches_pinned_go() {
    let path = std::env::var_os("TALA_SOURCE_OVG_HIERARCHY_BUILD_INPUTS")
        .expect("set TALA_SOURCE_OVG_HIERARCHY_BUILD_INPUTS");
    let data = std::fs::read(path).unwrap();
    let inputs = serde_json::from_slice::<Vec<Fixture>>(&data).unwrap();
    for fixture in inputs {
        let mut arena = fixture.arena();
        let limits = OvgBuildLimits {
            work: fixture.limit.unwrap_or(OvgBuildLimits::default().work),
            ..OvgBuildLimits::default()
        };
        let (result, usage) = run(&mut arena, limits);
        let trace = match result {
            Ok(ovg) => {
                let id = |slot: usize| arena.ordered_graph.nodes[slot].id;
                let points: Vec<_> = ovg
                    .active
                    .iter()
                    .map(|&slot| {
                        let vertex = &ovg.vertices[slot];
                        let mut owners: Vec<_> = vertex
                            .owners
                            .iter()
                            .map(|owner| (id(owner.node), owner.sides, owner.center))
                            .collect();
                        owners.sort_unstable();
                        assert_eq!(ovg.vertex_at(vertex.point), Some(slot));
                        (bits(vertex.point), owners)
                    })
                    .collect();
                let mut ports: Vec<_> = ovg
                    .ports
                    .into_iter()
                    .map(|(node, slots)| (id(node), slots))
                    .collect();
                ports.sort_unstable_by_key(|&(node, _)| node);
                json!({"status": "ok","points": points, "ports": ports})
            }
            Err(Error::WorkLimit) => json!({"status":"limit"}),
            Err(e) => panic!("{e:?}"),
        };
        let bodies: Vec<_> = arena
            .node_state
            .iter()
            .enumerate()
            .map(|(node, state)| {
                let body = &arena.ordered_graph.nodes[node];
                (
                    bits(state.top_left.unwrap()),
                    bits(Point {
                        x: body.width,
                        y: body.height,
                    }),
                )
            })
            .collect();
        let result = json!({"trace": trace, "work": usage, "restored": bodies});
        println!("TALA_SOURCE_OVG_HIERARCHY_BUILD {result}");
    }
}

fn bits(Point { x, y }: Point) -> [String; 2] {
    [x, y].map(|value| format!("{:016x}", value.to_bits()))
}
