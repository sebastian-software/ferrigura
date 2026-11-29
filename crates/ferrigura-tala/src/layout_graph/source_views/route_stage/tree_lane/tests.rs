// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::ovg::OvgBuildLimits;
use super::*;
use crate::layout_graph::source_views::{TreeView, tests::arena};
use crate::{limits::Cancellation, ovg_seed::D2ShapeKind};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct RecordedVisibility {
    points: Vec<[f64; 2]>,
    ports: Vec<Vec<usize>>,
    centers: Vec<isize>,
    owners: Vec<Vec<[usize; 3]>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    adjacent: Vec<Vec<usize>>,
}

impl TreeVisibility for RecordedVisibility {
    fn point(&self, vertex: usize) -> Point {
        let [x, y] = self.points[vertex];
        Point { x, y }
    }

    fn vertex_at(&self, point: Point) -> Option<usize> {
        self.points.iter().position(|&p| p == [point.x, point.y])
    }

    fn insert_vertex(&mut self, point: Point) -> usize {
        let index = self.points.len();
        self.points.push([point.x, point.y]);
        self.owners.push(Vec::new());
        index
    }

    fn ports(&self, node: usize) -> &[usize] {
        &self.ports[node]
    }

    fn center(&self, node: usize) -> Option<usize> {
        usize::try_from(self.centers[node]).ok()
    }

    fn has_port_owner(&self, vertex: usize, node: usize) -> bool {
        self.owners[vertex].iter().any(|&[slot, _, _]| slot == node)
    }

    fn port_owners(&self, vertex: usize) -> impl Iterator<Item = usize> {
        self.owners[vertex].iter().map(|&[slot, _, _]| slot)
    }

    fn neighbors(&self, vertex: usize) -> impl Iterator<Item = usize> {
        self.adjacent[vertex].iter().copied()
    }

    fn add_tree_port(&mut self, node: usize, vertex: usize, side: Direction) {
        self.ports[node].push(vertex);
        let side = match side {
            Direction::Top => 1,
            Direction::Left => 2,
            Direction::Bottom => 4,
            Direction::Right => 8,
        };
        self.owners[vertex].push([node, side, 0]);
        self.owners[vertex].sort_unstable_by_key(|owner| owner[0]);
    }
}

fn graph(row: &[Value]) -> GraphArena {
    let bodies = row[2].as_array().unwrap();
    let shapes = row[3].as_array().unwrap();
    let edges: Vec<[usize; 2]> = serde_json::from_value(row[4].clone()).unwrap();
    let arrows: Vec<[String; 2]> = serde_json::from_value(row[5].clone()).unwrap();
    let mut arena = arena(bodies.len(), &edges);
    for (slot, fields) in bodies.iter().enumerate() {
        let [x, y, width, height] = std::array::from_fn(|i| fields[i].as_f64().unwrap());
        let node = &mut arena.ordered_graph.nodes[slot];
        [node.width, node.height] = [width, height];
        let state = &mut arena.node_state[slot];
        state.top_left = Some(Point { x, y });
        state.source_shape = D2ShapeKind::from_type_name(shapes[slot].as_str().unwrap());
    }
    arena.edge_arrowheads.extend(arrows.into_iter().enumerate());
    let orientation = match row[1].as_u64().unwrap() {
        4 => Direction::Top,
        5 => Direction::Right,
        6 => Direction::Bottom,
        7 => Direction::Left,
        _ => unreachable!(),
    };
    for slot in 0..3 {
        arena.tree_records.push(TreeView {
            node: slot + 1,
            children: if slot == 0 {
                vec![TreeId(2)]
            } else {
                Vec::new()
            },
            parent: (slot == 2).then_some(TreeId(0)),
            sentinel_edge: Some(slot),
            orientation: Some(orientation),
        });
    }
    let view = arena.root();
    arena
        .trees_mut(view)
        .insert(Some(0), vec![TreeId(0), TreeId(1)]);
    arena.replace_node_to_tree(
        view,
        [(1, TreeId(0)), (2, TreeId(1)), (3, TreeId(2))].into(),
    );
    arena
}

#[test]
fn source_ovg_tree_lane_matches_pinned_go() {
    let live = std::env::var_os("TALA_SOURCE_OVG_TREE_OBSERVATIONS")
        .map(std::fs::read_to_string)
        .transpose()
        .unwrap();
    let receipts: Vec<Vec<Value>> = serde_json::from_str(live.as_deref().unwrap_or(include_str!(
        "../../../../../../../tools/tala-pilot/fixtures/source-ovg-tree.json"
    )))
    .unwrap();
    assert_eq!(receipts.len(), 5);
    for row in receipts {
        let name = row[0].as_str().unwrap();
        let arena = graph(&row);
        let view = arena.root();

        let pre: RecordedVisibility = serde_json::from_value(row[6].clone()).unwrap();
        let after: RecordedVisibility = serde_json::from_value(row[7].clone()).unwrap();
        let linked: RecordedVisibility = serde_json::from_value(row[8].clone()).unwrap();
        let mut actual = pre.clone();
        let node_limit = row[13].as_u64().unwrap();
        let mut stage = SourceRouteGuard::new(Cancellation::None, 500_000_000).unwrap();
        let mut work = SourceOvgBuild::new(
            Cancellation::None,
            OvgBuildLimits {
                nodes: node_limit,
                ..OvgBuildLimits::default()
            },
            &stage,
        )
        .unwrap();
        arena
            .add_source_tree_vertices(view, &mut actual, &mut work, &mut stage)
            .unwrap();
        work.flush(&mut stage).unwrap();
        assert_eq!(stage.used(), row[12].as_u64().unwrap(), "{name}: work");
        assert_eq!(actual, after, "{name}: geometry and canonical owner rows");

        let mut too_small = SourceOvgBuild::new(
            Cancellation::None,
            OvgBuildLimits {
                nodes: node_limit - 1,
                ..OvgBuildLimits::default()
            },
            &stage,
        )
        .unwrap();
        assert_eq!(
            arena.add_source_tree_vertices(view, &mut pre.clone(), &mut too_small, &mut stage),
            Err(Error::WorkLimit),
            "{name}: allocation guard"
        );

        let internal = arena.source_internal_tree_edges(view).unwrap();
        let fixed = arena
            .source_add_isolated_tree_edges(view, internal.clone())
            .unwrap();
        let sorted = |values: HashSet<usize>| {
            let mut result = values.into_iter().collect::<Vec<_>>();
            result.sort_unstable();
            result
        };
        let routes = arena
            .source_tree_routes(view, &linked)
            .unwrap()
            .into_iter()
            .map(|route| {
                std::iter::once(route.edge)
                    .chain(route.vertices)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let expected = json!(row);
        let actual = json!([
            name,
            row[1],
            row[2],
            row[3],
            row[4],
            row[5],
            pre,
            actual,
            linked,
            sorted(internal),
            sorted(fixed),
            routes,
            row[12],
            node_limit,
        ]);
        if std::env::var_os("TALA_SOURCE_OVG_TREE_TRACE").is_some() {
            println!("FERRIGURA_OVG_TREE {actual}");
        }
        assert_eq!(
            actual.as_array().unwrap()[9..12],
            expected.as_array().unwrap()[9..12],
            "{name}: membership and linked routes"
        );
    }
}
