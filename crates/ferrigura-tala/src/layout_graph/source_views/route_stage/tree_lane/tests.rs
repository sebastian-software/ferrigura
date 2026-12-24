// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::ovg::OvgBuildLimits;
use super::*;
use crate::fast_hash::FastHashSet;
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
                vec![TreeId(2)].into()
            } else {
                Default::default()
            },
            parent: (slot == 2).then_some(TreeId(0)),
            sentinel_edge: Some(slot),
            orientation: Some(orientation),
        });
    }
    let view = arena.root();
    arena
        .trees_mut(view)
        .insert(Some(0), vec![TreeId(0), TreeId(1)].into());
    arena.replace_node_to_tree(
        view,
        [(1, TreeId(0)), (2, TreeId(1)), (3, TreeId(2))]
            .into_iter()
            .collect(),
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
        let sorted = |values: FastHashSet<usize>| {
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

#[test]
fn source_tree_annotations_match_pinned_go() {
    let receipts: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../../../../tools/tala-pilot/fixtures/source-tree-annotations.json"
    ))
    .unwrap();
    for expected in receipts {
        let name = expected[0].as_str().unwrap();
        let pairs = if name == "several-parents" {
            vec![[0, 1], [1, 2], [1, 3], [2, 5]]
        } else if name == "attached" {
            vec![[0, 1], [1, 2], [1, 3], [0, 4]]
        } else {
            vec![[0, 1], [1, 2], [1, 3]]
        };
        let arena = arena(6, &pairs);
        let view = arena.root();
        let visibility = RecordedVisibility {
            points: Vec::new(),
            ports: vec![vec![0; 12]; 6],
            centers: Vec::new(),
            owners: Vec::new(),
            adjacent: Vec::new(),
        };
        let prepared = if name == "attached" {
            1..3
        } else {
            0..pairs.len()
        };
        let routes = prepared
            .map(|edge| SourceTreeRoute {
                node: pairs[edge][1],
                edge,
                vertices: Vec::new(),
                from_port: Point { x: 0., y: 0. },
                to_port: Point { x: 0., y: 0. },
                parent_annotation: (edge != 0 && !(edge == 2 && name == "single-caption"))
                    .then_some(pairs[edge][0]),
            })
            .collect::<Vec<_>>();
        let mut stage = SourceRouteGuard::new(Cancellation::None, 500_000_000).unwrap();
        let mut build =
            SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
        let reopen = arena
            .source_tree_annotation_candidates(
                view,
                &visibility,
                &routes,
                routes.len(),
                &mut build,
                &mut stage,
            )
            .unwrap()
            .reopened;
        build.flush(&mut stage).unwrap();
        let ready = routes
            .iter()
            .map(|route| route.edge)
            .filter(|edge| !reopen.contains(edge))
            .collect::<Vec<_>>();
        let fallback = if reopen.is_empty() { 0 } else { routes.len() };
        let actual = json!([name, pairs.len(), ready, fallback, stage.used()]);
        if std::env::var_os("TALA_SOURCE_OVG_TREE_TRACE").is_some() {
            println!("FERRIGURA_TREE_ANNOTATION {actual}");
        }
        assert_eq!(actual, expected);
    }
}

#[test]
fn source_add_tree_nodes_shares_occupied_aligned_port() {
    let live = std::env::var_os("TALA_SOURCE_OVG_OCCUPIED_TREE_OBSERVATIONS")
        .map(std::fs::read_to_string)
        .transpose()
        .unwrap();
    let receipts: Vec<Vec<Value>> = serde_json::from_str(live.as_deref().unwrap_or(include_str!(
        "../../../../../../../tools/tala-pilot/fixtures/source-ovg-occupied-tree-port.json"
    )))
    .unwrap();
    assert_eq!(receipts.len(), 2);
    for expected in receipts {
        let reversed = expected[0].as_bool().unwrap();
        let pairs = if reversed { [[1, 0]] } else { [[0, 1]] };
        let mut arena = arena(3, &pairs);
        for (slot, [x, y, width, height]) in [
            [0., 0., 101., 100.],
            [0., 200., 100., 100.],
            [41., 200., 20., 20.],
        ]
        .into_iter()
        .enumerate()
        {
            let node = &mut arena.ordered_graph.nodes[slot];
            [node.width, node.height] = [width, height];
            arena.node_state[slot].top_left = Some(Point { x, y });
        }
        let view = arena.root();
        arena.tree_records.push(TreeView {
            node: 1,
            parent: None,
            children: Default::default(),
            sentinel_edge: Some(0),
            orientation: Some(Direction::Bottom),
        });
        arena.replace_node_to_tree(view, [(1, TreeId(0))].into_iter().collect());

        let pre: RecordedVisibility = serde_json::from_value(expected[1].clone()).unwrap();
        let mut actual = pre.clone();
        let mut stage = SourceRouteGuard::new(Cancellation::None, 500_000_000).unwrap();
        let mut build =
            SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
        arena
            .add_source_tree_vertices(view, &mut actual, &mut build, &mut stage)
            .unwrap();

        let linked: RecordedVisibility = serde_json::from_value(expected[3].clone()).unwrap();
        let canonical = linked.vertex_at(Point { x: 51., y: 200. }).unwrap();
        assert!(linked.has_port_owner(canonical, 2));
        assert!(linked.has_port_owner(canonical, 1));
        assert!(
            linked.owners[canonical]
                .iter()
                .any(|&[node, sides, _]| node == 1 && sides & 1 != 0)
        );
        assert!(linked.ports(1).contains(&canonical));
        let path = arena
            .source_tree_path(TreeId(0), &linked, &PortArrowheads::new(), None)
            .unwrap();
        let child_port = if reversed { path.source } else { path.target };
        assert_eq!(child_port.vertex(), Some(canonical));
        let route = arena
            .source_route_sentinel(1, &path, &linked)
            .unwrap()
            .unwrap();
        let child_port_node = if reversed {
            route.vertices[1]
        } else {
            route.vertices[route.vertices.len() - 2]
        };
        assert_eq!(child_port_node, canonical);

        let expanded: RecordedVisibility = serde_json::from_value(expected[2].clone()).unwrap();
        assert_eq!(actual, expanded);
        assert_eq!(
            u64::try_from(canonical).unwrap(),
            expected[4].as_u64().unwrap()
        );
        let vertices: Vec<usize> = serde_json::from_value(expected[5].clone()).unwrap();
        assert_eq!(route.vertices, vertices);
        let actual = json!([reversed, pre, actual, linked, canonical, route.vertices]);
        if std::env::var_os("TALA_SOURCE_OVG_TREE_TRACE").is_some() {
            println!("FERRIGURA_OVG_TREE_OCCUPIED {actual}");
        }
    }
}

#[test]
fn source_ovg_tree_path_alignment_matches_pinned_go() {
    let live = std::env::var_os("TALA_SOURCE_OVG_TREE_ALIGNMENT_OBSERVATIONS")
        .map(std::fs::read_to_string)
        .transpose()
        .unwrap();
    let mut receipts: Vec<Vec<Value>> =
        serde_json::from_str(live.as_deref().unwrap_or(include_str!(
            "../../../../../../../tools/tala-pilot/fixtures/source-ovg-tree-alignment.json"
        )))
        .unwrap();
    assert_eq!(receipts.len(), 1);
    let expected = receipts.pop().unwrap();
    let input = expected[0].as_array().unwrap();
    let mut arena = arena(5, &[[0, 1], [0, 2], [1, 3], [2, 4]]);
    for (slot, fields) in input.iter().enumerate() {
        let [x, y, width, height] = std::array::from_fn(|i| fields[i + 1].as_f64().unwrap());
        let node = &mut arena.ordered_graph.nodes[slot];
        node.id = fields[0].as_i64().unwrap();
        [node.width, node.height] = [width, height];
        arena.node_state[slot].top_left = Some(Point { x, y });
    }
    arena.node_state[2].source_shape = Some(D2ShapeKind::StoredData);
    let view = arena.root();
    crate::layout_graph::source_trees::preprocess_trees(&mut arena, view, Cancellation::None)
        .unwrap();
    arena
        .place_source_trees(view, None, Cancellation::None)
        .unwrap();
    let placed = (0..input.len())
        .map(|slot| {
            let state = &arena.node_state[slot];
            let body = &arena.ordered_graph.nodes[slot];
            let origin = state.top_left.unwrap();
            [origin.x, origin.y, body.width, body.height]
        })
        .collect::<Vec<_>>();
    let expected_placed: Vec<[f64; 4]> = serde_json::from_value(expected[1].clone()).unwrap();
    assert_eq!(placed, expected_placed);
    let linked: RecordedVisibility = serde_json::from_value(expected[2].clone()).unwrap();
    let tree = arena.node_to_tree(view).unwrap()[&4];
    let path = arena
        .source_tree_path(tree, &linked, &PortArrowheads::new(), None)
        .unwrap();
    let route = arena
        .source_route_sentinel(4, &path, &linked)
        .unwrap()
        .unwrap();
    let basic: RecordedVisibility = serde_json::from_value(expected[4].clone()).unwrap();
    let mut expanded = basic.clone();
    let mut stage = SourceRouteGuard::new(Cancellation::None, 500_000_000).unwrap();
    let mut work =
        SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
    arena
        .add_source_tree_vertices(view, &mut expanded, &mut work, &mut stage)
        .unwrap();
    assert_eq!(expanded.ports(4).len(), 13);

    for edge in route.vertices[1..route.vertices.len() - 2].windows(2) {
        assert_eq!(linked.point(edge[0]).x, linked.point(edge[1]).x);
    }
    let expected_vertices: Vec<usize> = serde_json::from_value(expected[3].clone()).unwrap();
    assert_eq!(route.vertices, expected_vertices);
    if std::env::var_os("TALA_SOURCE_OVG_TREE_TRACE").is_some() {
        println!(
            "FERRIGURA_OVG_TREE_ALIGNMENT {}",
            json!([expected[0], placed, linked, route.vertices, basic])
        );
    }
}
