// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{geometry_image,transaction_marks}_test.go.

use super::*;
use crate::fast_hash::FastHashMap;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::tests::arena;

fn draw(rng: &mut GoRand, bound: usize) -> f64 {
    f64::from(u32::try_from(rng.int31n(bound)).unwrap())
}

struct BoxFixture {
    size: [f64; 2],
    top_left: Point,
    parent: Option<usize>,
    active: bool,
    is_container: bool,
    margin: [f64; 4],
}

fn random_container_graph(rng: &mut GoRand) -> GraphArena {
    let count = 4 + rng.int31n(40);
    let mut nodes = Vec::with_capacity(count);
    let mut containers = Vec::new();
    for slot in 0..count {
        let size = [20. + draw(rng, 200), 20. + draw(rng, 200)];
        let top_left = Point {
            x: draw(rng, 1500),
            y: draw(rng, 1500),
        };
        let parent = (!containers.is_empty() && rng.int31n(3) != 0)
            .then(|| containers[rng.int31n(containers.len())]);
        let active = rng.int31n(6) != 0;
        let is_container = rng.int31n(3) == 0;
        if is_container {
            containers.push(slot);
        }
        nodes.push(BoxFixture {
            size,
            top_left,
            parent,
            active,
            is_container,
            margin: [0.; 4],
        });
    }

    let mut pairs = Vec::new();
    let mut minimum = Vec::new();
    for _ in 0..count {
        let from = rng.int31n(count);
        let to = rng.int31n(count);
        if from != to {
            pairs.push([from, to]);
            minimum.push([draw(rng, 120), draw(rng, 120)]);
        }
    }
    for node in &mut nodes {
        if rng.int31n(5) == 0 {
            let top = draw(rng, 40);
            let left = draw(rng, 40);
            node.margin = [left, top, 0., 0.];
        }
    }

    let mut graph = arena(count, &pairs);
    let view = graph.root();
    graph.view_mut(view).nodes.clear();
    graph.containers_mut(view).clear();
    for (slot, node) in nodes.into_iter().enumerate() {
        let record = &mut graph.ordered_graph.nodes[slot];
        [record.width, record.height] = node.size;
        record.parent = node.parent;
        let state = &mut graph.node_state[slot];
        state.top_left = Some(node.top_left);
        state.is_container = node.is_container;
        state.source_shape_is_unset = true;
        state.margin = node.margin;
        if node.active {
            graph.view_mut(view).nodes.push(slot);
        }
        graph
            .containers_mut(view)
            .entry(node.parent)
            .or_default()
            .push(slot);
    }
    for (edge, min) in graph.ordered_graph.edges.iter_mut().zip(minimum) {
        [edge.min_width, edge.min_height] = min;
        edge.target_arrow = false;
    }
    graph
}

#[derive(PartialEq)]
struct ReferenceGeometry {
    order: Vec<usize>,
    nodes: FastHashMap<usize, [u64; 5]>,
    positions: FastHashMap<usize, Option<u64>>,
}

impl ReferenceGeometry {
    fn capture(graph: &GraphArena) -> Self {
        let view = graph.root();
        let order = graph.view(view).nodes.clone();
        let mut image = Self {
            order: order.clone(),
            nodes: FastHashMap::default(),
            positions: FastHashMap::default(),
        };
        for node in order {
            image.record(graph, view, node);
        }
        for (&container, children) in graph.containers(view) {
            if let Some(container) = container {
                image.record(graph, view, container);
            }
            for &child in children {
                image.record(graph, view, child);
            }
        }
        image
    }

    fn record(&mut self, graph: &GraphArena, view: ViewId, node: usize) {
        if self.nodes.contains_key(&node) {
            return;
        }
        let state = &graph.node_state[node];
        let body = &graph.ordered_graph.nodes[node];
        let [x, y] = state
            .top_left
            .map_or([0, 0], |p| [p.x.to_bits(), p.y.to_bits()]);
        self.nodes
            .insert(node, [1, x, y, body.width.to_bits(), body.height.to_bits()]);
        self.positions
            .insert(node, state.top_left.map(|_| state.position_identity));
        if let Some(children) = graph.containers(view).get(&Some(node)) {
            for &child in children {
                self.record(graph, view, child);
            }
        }
    }
}

#[test]
fn source_geometry_image_matches_independent_map_fingerprint() {
    let mut agree = 0;
    let mut differ = 0;
    for seed in 0..400 {
        let mut rng = GoRand::new(seed);
        let mut graph = random_container_graph(&mut rng);
        let view = graph.root();
        let mut before = GapGeometryImage::default();
        let mut after = GapGeometryImage::default();
        before.capture(&graph, view).unwrap();
        let reference = ReferenceGeometry::capture(&graph);
        let mut node_id = 0;
        let mut mutation = -1;
        if rng.int31n(2) == 0 {
            let order = &graph.view(view).nodes;
            let slot = order[rng.int31n(order.len())];
            node_id = graph.ordered_graph.nodes[slot].id;
            mutation = i32::try_from(rng.int31n(6)).unwrap();
            match mutation {
                0 => graph.node_state[slot].top_left.as_mut().unwrap().x += 1.,
                1 => {
                    let state = &mut graph.node_state[slot];
                    state.position_identity = state.position_identity.wrapping_add(1);
                }
                2 => graph.ordered_graph.nodes[slot].width = -0.0,
                3 => graph.ordered_graph.nodes[slot].height = f64::from_bits(0x7ff8_0000_0000_0001),
                4 => {
                    let order = &mut graph.view_mut(view).nodes;
                    let last = order.len() - 1;
                    if last > 0 {
                        order.swap(0, last);
                    }
                }
                5 => graph.node_state[slot].top_left.as_mut().unwrap().y += 0.,
                _ => unreachable!("draw bound"),
            }
        }
        after.capture(&graph, view).unwrap();
        let got = before == after;
        let want = reference == ReferenceGeometry::capture(&graph);
        assert_eq!(got, want, "seed {seed}");
        if want {
            agree += 1;
        } else {
            differ += 1;
        }
        println!(
            "TALA_LAYOUTGRAPH_SORT_IMAGE {}",
            serde_json::json!([
                format!("geometry image {seed}"),
                [
                    got,
                    want,
                    node_id,
                    mutation,
                    graph.view(view).nodes.len(),
                    reference.nodes.len()
                ]
            ])
        );
    }
    assert!(agree > 0 && differ > 0);
}
