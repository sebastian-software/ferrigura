// SPDX-License-Identifier: MPL-2.0

use std::{cell::Cell, rc::Rc};

use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::layout_graph::{
    Direction,
    source_views::{ClusterId, ClusterView, route_stage::ovg::OvgBuildLimits, tests::arena},
};
use crate::limits::{CancelReason, Cancellation};
use crate::ovg_seed::point_key;

#[derive(Deserialize)]
struct BodyInput {
    #[serde(rename = "box")]
    bounds: [f64; 4],
    parent: isize,
    invisible: bool,
}

#[derive(Deserialize)]
struct VertexInput {
    point: [f64; 2],
    owners: Vec<[usize; 2]>,
}

#[derive(Default)]
struct RoutingVertex {
    point: [f64; 2],
    owners: Vec<usize>,
    neighbors: Vec<usize>,
    container: Option<usize>,
    near: FastHashSet<usize>,
    center: bool,
    index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mutation {
    Container(usize, usize),
    NearPort(usize, usize),
}

#[derive(Default)]
struct Visibility {
    inside: Vec<usize>,
    occupied: FastHashMap<(u64, u64), usize>,
    active: Vec<usize>,
    vertices: Vec<RoutingVertex>,
    edges: Vec<(usize, usize, f64)>,
    centers: Vec<Option<usize>>,
    ports: FastHashMap<usize, Vec<usize>>,
    mutation: Option<Rc<Cell<Option<Mutation>>>>,
}

impl TreeVisibility for Visibility {
    fn point(&self, vertex: usize) -> Point {
        let [x, y] = self.vertices[vertex].point;
        Point { x, y }
    }

    fn vertex_at(&self, point: Point) -> Option<usize> {
        self.occupied.get(&point_key(point)).copied()
    }

    fn insert_vertex(&mut self, point: Point) -> usize {
        let vertex = self.vertices.len();
        self.vertices.push(RoutingVertex {
            point: [point.x, point.y],
            ..RoutingVertex::default()
        });
        self.activate_center(vertex);
        vertex
    }

    fn ports(&self, node: usize) -> &[usize] {
        self.ports.get(&node).map_or(&[], Vec::as_slice)
    }

    fn center(&self, node: usize) -> Option<usize> {
        self.centers[node]
    }

    fn has_port_owner(&self, vertex: usize, node: usize) -> bool {
        self.vertices[vertex].owners.contains(&node)
    }

    fn port_owners(&self, vertex: usize) -> impl Iterator<Item = usize> {
        self.vertices[vertex].owners.iter().copied()
    }

    fn neighbors(&self, vertex: usize) -> impl Iterator<Item = usize> {
        self.vertices[vertex].neighbors.iter().copied()
    }

    fn add_tree_port(&mut self, node: usize, vertex: usize, _side: Direction) {
        self.ports.entry(node).or_default().push(vertex);
        self.vertices[vertex].owners.push(node);
    }
}

impl PostSweepVisibility for Visibility {
    fn inside_nodes(&self) -> &[usize] {
        &self.inside
    }

    fn active_vertices(&self) -> &[usize] {
        &self.active
    }

    fn owners_with_port_rows(&self) -> impl Iterator<Item = usize> {
        self.ports.keys().copied()
    }

    fn is_node_center(&self, vertex: usize) -> bool {
        self.vertices[vertex].center
    }

    fn register_center(&mut self, node: usize, point: Point, visible: bool) -> usize {
        let slot = self.vertices.len();
        self.vertices.push(RoutingVertex {
            point: [point.x, point.y],
            center: visible,
            ..RoutingVertex::default()
        });
        self.centers[node] = Some(slot);
        slot
    }

    fn activate_center(&mut self, vertex: usize) {
        self.active.push(vertex);
        self.occupied.insert(point_key(self.point(vertex)), vertex);
    }

    fn connect_post_sweep_vertices(&mut self, from: usize, to: usize, distance: f64) {
        self.edges.push((from, to, distance));
        self.vertices[from].neighbors.push(to);
        self.vertices[to].neighbors.push(from);
    }

    fn retain_active_vertices(&mut self, kept: &[usize]) {
        self.active.clear();
        self.active.extend_from_slice(kept);
    }

    fn set_vertex_container(&mut self, vertex: usize, container: usize) {
        self.vertices[vertex].container = Some(container);
        if let Some(mutation) = &self.mutation {
            mutation.set(Some(Mutation::Container(vertex, container)));
        }
    }

    fn flag_vertex_near_port(&mut self, vertex: usize, owner: usize) {
        self.vertices[vertex].near.insert(owner);
        if let Some(mutation) = &self.mutation {
            mutation.set(Some(Mutation::NearPort(vertex, owner)));
        }
    }

    fn set_vertex_index(&mut self, vertex: usize, index: usize) {
        self.vertices[vertex].index = index;
    }
}

fn fixture(input: &[Value]) -> (GraphArena, Visibility) {
    let name = input[0].as_str().unwrap();
    let bodies: Option<Vec<BodyInput>> = serde_json::from_value(input[1].clone()).unwrap();
    let bodies = bodies.unwrap_or_default();
    let vertices: Vec<VertexInput> = serde_json::from_value(input[2].clone()).unwrap();
    let edges: Vec<[usize; 2]> = serde_json::from_value(input[3].clone()).unwrap();
    let inside: Option<Vec<usize>> = serde_json::from_value(input[4].clone()).unwrap();
    let mut arena = arena(bodies.len(), &[]);
    let view = arena.root();
    arena.containers_mut(view).clear();
    for (slot, body) in bodies.iter().enumerate() {
        let [x, y, width, height] = body.bounds;
        let parent = usize::try_from(body.parent).ok();
        let node = &mut arena.ordered_graph.nodes[slot];
        [node.width, node.height] = [width, height];
        node.parent = parent;
        arena.node_state[slot].top_left = Some(Point { x, y });
        arena.node_state[slot].invisible = body.invisible;
        if let Some(parent) = parent {
            arena.node_state[parent].is_container = true;
        }
        arena
            .containers_mut(view)
            .entry(parent)
            .or_default()
            .push(slot);
    }
    if name == "cluster-body" {
        arena.node_state[6].is_cluster_vessel = true;
        arena.node_state[1].cluster = Some(ClusterId(0));
        arena.cluster_records.push(ClusterView {
            vessel: Some(6),
            nodes: vec![1].into(),
            ..ClusterView::default()
        });
        arena.clusters_mut(view).insert(6, ClusterId(0));
        arena.containers_mut(view).insert(Some(0), vec![3, 6]);
    }
    let mut visibility = Visibility {
        inside: inside.unwrap_or_default(),
        centers: vec![None; bodies.len()],
        ..Visibility::default()
    };
    for vertex in vertices {
        let [x, y] = vertex.point;
        let slot = visibility.insert_vertex(Point { x, y });
        for [owner, _] in vertex.owners {
            visibility.vertices[slot].owners.push(owner);
            visibility.ports.entry(owner).or_default().push(slot);
        }
    }
    for [from, to] in edges {
        let distance = source_ovg_distance(visibility.point(from), visibility.point(to));
        visibility.connect_post_sweep_vertices(from, to, distance);
    }
    (arena, visibility)
}

fn observed(visibility: &Visibility) -> Vec<Value> {
    let index = |slot: Option<usize>| slot.map_or(-1, |index| isize::try_from(index).unwrap());
    let vertices = visibility
        .vertices
        .iter()
        .enumerate()
        .map(|(slot, v)| {
            let mut near = v.near.iter().copied().collect::<Vec<_>>();
            near.sort_unstable();
            json!([
                v.point,
                v.center,
                index(v.container),
                near,
                v.index,
                visibility.vertex_at(visibility.point(slot)).unwrap()
            ])
        })
        .collect::<Vec<_>>();
    let edges = visibility
        .edges
        .iter()
        .map(|&(a, b, distance)| json!([a, b, format!("{:016x}", distance.to_bits())]))
        .collect::<Vec<_>>();
    vec![
        json!(vertices),
        json!(visibility.active),
        json!(
            visibility
                .centers
                .iter()
                .copied()
                .map(index)
                .collect::<Vec<_>>()
        ),
        json!(edges),
    ]
}

#[test]
fn source_ovg_storage_matches_pinned_go_post_sweep() {
    use super::super::ports::SourceOvg;
    use crate::ovg_seed::PortOwner;

    let receipts: Vec<Vec<Value>> = serde_json::from_str(include_str!(
        "../../../../../../../../tools/tala-pilot/fixtures/source-ovg-post-sweep.json"
    ))
    .unwrap();
    let maybe_index =
        |slot: Option<usize>| slot.map_or(-1, |index| isize::try_from(index).unwrap());
    for input in receipts {
        let name = input[0].as_str().unwrap();
        let (arena, start) = fixture(&input);
        let vertices: Vec<VertexInput> = serde_json::from_value(input[2].clone()).unwrap();
        let mut ovg = SourceOvg::new(start.inside);
        for vertex in vertices {
            let [x, y] = vertex.point;
            let slot = ovg.insert_vertex(Point { x, y });
            for [owner, sides] in vertex.owners {
                ovg.vertices[slot].owners.push(PortOwner {
                    node: owner,
                    sides: u8::try_from(sides).unwrap(),
                    center: false,
                });
                ovg.ports.entry(owner).or_default().push(slot);
            }
        }
        for (from, to, distance) in start.edges {
            ovg.connect_charged(from, to, distance);
        }
        let mut stage = SourceRouteGuard::new(Cancellation::None, 500_000_000).unwrap();
        let mut work = SourceOvgBuild::new(
            Cancellation::None,
            OvgBuildLimits {
                nodes: input[10].as_u64().unwrap(),
                edges: input[11].as_u64().unwrap(),
                ..OvgBuildLimits::default()
            },
            &stage,
        )
        .unwrap();
        arena
            .finalize_source_ovg(arena.root(), &mut ovg, &mut work, &mut stage)
            .unwrap();
        assert_eq!(json!(stage.used()), input[9][4], "{name}: complete work");
        let vertices: Vec<_> = ovg
            .states
            .iter()
            .enumerate()
            .map(|(slot, state)| {
                let point = ovg.point(slot);
                let mut near: Vec<_> = state.near.iter().copied().collect();
                near.sort_unstable();
                json!([
                    [point.x, point.y],
                    state.center,
                    maybe_index(state.container),
                    near,
                    state.index,
                    ovg.vertex_at(point).unwrap()
                ])
            })
            .collect();
        let edges: Vec<_> = ovg
            .edges
            .iter()
            .map(|edge| {
                json!([
                    edge.ends[0],
                    edge.ends[1],
                    format!("{:016x}", edge.distance.to_bits())
                ])
            })
            .collect();
        let centers: Vec<_> = (0..arena.node_state.len())
            .map(|node| maybe_index(ovg.center(node)))
            .collect();
        for (actual, expected) in [
            json!(vertices),
            json!(ovg.active),
            json!(centers),
            json!(edges),
        ]
        .iter()
        .zip(&input[5..9])
        {
            assert_eq!(
                normalize_numbers(actual),
                normalize_numbers(expected),
                "{name}"
            );
        }
    }
}

#[test]
fn source_ovg_post_sweep_matches_pinned_go() {
    let live = std::env::var_os("TALA_SOURCE_OVG_POST_SWEEP_OBSERVATIONS")
        .map(std::fs::read_to_string)
        .transpose()
        .unwrap();
    let receipts: Vec<Vec<Value>> = serde_json::from_str(live.as_deref().unwrap_or(include_str!(
        "../../../../../../../../tools/tala-pilot/fixtures/source-ovg-post-sweep.json"
    )))
    .unwrap();
    assert_eq!(receipts.len(), 4);
    for input in receipts {
        let name = input[0].as_str().unwrap();
        let (arena, mut visibility) = fixture(&input);
        let view = arena.root();
        let limits = OvgBuildLimits {
            nodes: input[10].as_u64().unwrap(),
            edges: input[11].as_u64().unwrap(),
            ..OvgBuildLimits::default()
        };
        let mut stage = SourceRouteGuard::new(Cancellation::None, 500_000_000).unwrap();
        let mut work = SourceOvgBuild::new(Cancellation::None, limits, &stage).unwrap();
        let mut steps = Vec::new();
        arena
            .connect_source_ports_to_centers(&mut visibility, &mut work, &mut stage)
            .unwrap();
        steps.push(stage.used());
        remove_source_isolated_vertices(&mut visibility, &mut work, &mut stage).unwrap();
        steps.push(stage.used());
        arena
            .map_source_vertices_to_containers(view, &mut visibility, &mut work, &mut stage)
            .unwrap();
        steps.push(stage.used());
        flag_source_vertices_near_ports(&mut visibility, &mut work, &mut stage).unwrap();
        steps.push(stage.used());
        for index in 0..visibility.active_vertices().len() {
            work.step(&mut stage).unwrap();
            let vertex = visibility.active_vertices()[index];
            visibility.set_vertex_index(vertex, index);
        }
        steps.push(stage.used());
        assert_eq!(json!(steps), input[9], "{name}: per-phase work");
        let outputs = observed(&visibility);
        for (actual, expected) in outputs.iter().zip(&input[5..9]) {
            // The Go JSON records integer-valued coordinates without a
            // decimal point; the typed positions use f64 on both sides.
            assert_eq!(
                normalize_numbers(actual),
                normalize_numbers(expected),
                "{name}"
            );
        }

        let (arena, mut combined) = fixture(&input);
        let mut stage = SourceRouteGuard::new(Cancellation::None, 500_000_000).unwrap();
        let mut work = SourceOvgBuild::new(Cancellation::None, limits, &stage).unwrap();
        arena
            .finalize_source_ovg(view, &mut combined, &mut work, &mut stage)
            .unwrap();
        assert_eq!(observed(&combined), outputs);
        assert_eq!(stage.used(), steps[4]);
        if limits.nodes > 0 {
            let (arena, mut rejected) = fixture(&input);
            let mut stage = SourceRouteGuard::new(Cancellation::None, 500_000_000).unwrap();
            let mut work = SourceOvgBuild::new(
                Cancellation::None,
                OvgBuildLimits {
                    nodes: limits.nodes - 1,
                    ..limits
                },
                &stage,
            )
            .unwrap();
            assert_eq!(
                arena.connect_source_ports_to_centers(&mut rejected, &mut work, &mut stage),
                Err(Error::WorkLimit)
            );
            assert_eq!(
                rejected.active.len() + 1,
                rejected.vertices.len(),
                "{name}: retained detached center"
            );
        }

        if std::env::var_os("TALA_SOURCE_OVG_POST_SWEEP_TRACE").is_some() {
            let mut actual = input[..5].to_vec();
            actual.extend(outputs);
            actual.extend([json!(steps), json!(limits.nodes), json!(limits.edges)]);
            println!("FERRIGURA_OVG_POST_SWEEP {}", json!(actual));
        }
    }
}

fn normalize_numbers(value: &Value) -> Value {
    match value {
        Value::Number(number) => json!(number.as_f64().unwrap()),
        Value::Array(values) => json!(values.iter().map(normalize_numbers).collect::<Vec<_>>()),
        _ => value.clone(),
    }
}

#[test]
fn source_ovg_remove_isolated_nodes_keeps_connected_vertices_in_order() {
    let mut visibility = Visibility::default();
    for [x, y] in [[1., 2.], [5., 10.], [7., 11.]] {
        visibility.insert_vertex(Point { x, y });
    }
    let distance = source_ovg_distance(visibility.point(0), visibility.point(1));
    visibility.connect_post_sweep_vertices(0, 1, distance);
    let original_backing = visibility.active.as_ptr();

    let mut stage = SourceRouteGuard::new(Cancellation::None, 1_000_000).unwrap();
    let mut work =
        SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
    remove_source_isolated_vertices(&mut visibility, &mut work, &mut stage).unwrap();
    assert_eq!(visibility.active, [0, 1]);
    assert_eq!(visibility.active.as_ptr(), original_backing);
    assert_eq!(visibility.vertex_at(Point { x: 7., y: 11. }), Some(2));
}

#[test]
fn source_ovg_container_mapping_observes_cancellation_after_first_assignment() {
    let mut arena = arena(2, &[]);
    let view = arena.root();
    arena.containers_mut(view).insert(None, vec![0]);
    arena.containers_mut(view).insert(Some(0), vec![1]);
    arena.node_state[0].is_container = true;
    arena.ordered_graph.nodes[1].parent = Some(0);
    for (slot, x, size) in [(0, 0., 200.), (1, 10., 20.)] {
        arena.node_state[slot].top_left = Some(Point { x, y: x });
        let body = &mut arena.ordered_graph.nodes[slot];
        [body.width, body.height] = [size, size];
    }
    let found = Rc::new(Cell::new(None));
    let mut visibility = Visibility {
        mutation: Some(Rc::clone(&found)),
        ..Visibility::default()
    };
    visibility.insert_vertex(Point { x: 50., y: 50. });
    visibility.insert_vertex(Point { x: 100., y: 100. });
    let poll =
        || (found.get() == Some(Mutation::Container(0, 0))).then_some(CancelReason::Cancelled);
    let cancel = Cancellation::Poll(&poll);
    let mut stage = SourceRouteGuard::new(cancel, 1_000_000).unwrap();
    let mut work = SourceOvgBuild::new(cancel, OvgBuildLimits::default(), &stage).unwrap();
    assert_eq!(
        arena.map_source_vertices_to_containers(view, &mut visibility, &mut work, &mut stage),
        Err(Error::Cancelled)
    );
    assert_eq!(visibility.vertices[0].container, Some(0));
    assert_eq!(visibility.vertices[1].container, None);
}

#[test]
fn source_ovg_near_port_bfs_observes_cancellation_after_first_flag() {
    let found = Rc::new(Cell::new(None));
    let mut visibility = Visibility {
        mutation: Some(Rc::clone(&found)),
        ..Visibility::default()
    };
    let port = visibility.insert_vertex(Point { x: 20., y: 10. });
    let adjacent = visibility.insert_vertex(Point { x: 25., y: 10. });
    visibility.add_tree_port(0, port, Direction::Right);
    visibility.connect_post_sweep_vertices(port, adjacent, 5.);
    let poll = || {
        (found.get() == Some(Mutation::NearPort(adjacent, 0))).then_some(CancelReason::Cancelled)
    };
    let cancel = Cancellation::Poll(&poll);
    let mut stage = SourceRouteGuard::new(cancel, 1_000_000).unwrap();
    let mut work = SourceOvgBuild::new(cancel, OvgBuildLimits::default(), &stage).unwrap();
    assert_eq!(
        flag_source_vertices_near_ports(&mut visibility, &mut work, &mut stage),
        Err(Error::Cancelled)
    );
    assert!(visibility.vertices[adjacent].near.contains(&0));
}
