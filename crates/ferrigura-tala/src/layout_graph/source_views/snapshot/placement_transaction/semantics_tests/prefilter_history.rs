// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction_prefilter_test.go.

use super::*;
use crate::go_rand::GoRand;
use crate::layout_graph::{
    Label,
    leaf_clusters::Arrangement,
    source_views::{ClusterId, ClusterView, SequenceId, SequenceView},
};
use std::boxed::Box;

struct Body {
    parent: Option<usize>,
    height: f64,
    width: f64,
    depth: usize,
    children: Vec<usize>,
    margin: [f64; 4],
    loop_offsets: Option<Box<[Option<f64>; 9]>>,
    caption: Option<(i8, Label)>,
    fixed: Option<Point>,
    position: Point,
}

fn draw(rng: &mut GoRand, count: usize) -> f64 {
    f64::from(u32::try_from(rng.int31n(count)).unwrap())
}

fn on_grid(rng: &mut GoRand) -> Point {
    point(40.0 * draw(rng, 30), 40.0 * draw(rng, 20))
}

pub(in crate::layout_graph::source_views) fn prefilter_graph(rng: &mut GoRand) -> GraphArena {
    let count = 4 + rng.int31n(22);
    let mut bodies: Vec<Body> = Vec::with_capacity(count);
    for slot in 0..count {
        let width = 20.0 + 10.0 * draw(rng, 12);
        let height = 20.0 + 10.0 * draw(rng, 12);
        let parent = if slot > 0 && rng.int31n(3) == 0 {
            let candidate = rng.int31n(slot);
            (bodies[candidate].depth < 3).then_some(candidate)
        } else {
            None
        };
        let mut body = Body {
            parent,
            width,
            height,
            depth: 0,
            children: Vec::new(),
            margin: [0.0; 4],
            loop_offsets: None,
            caption: None,
            fixed: None,
            position: point(0.0, 0.0),
        };
        if let Some(parent) = parent {
            body.depth = bodies[parent].depth + 1;
            bodies[parent].children.push(slot);
        }
        if rng.int31n(5) == 0 {
            let [top, bottom, left, right] = std::array::from_fn(|_| draw(rng, 40));
            body.margin = [left, top, right, bottom];
        }
        if rng.int31n(8) == 0 {
            let [top, left, right, bottom] = std::array::from_fn(|_| Some(draw(rng, 30)));
            body.loop_offsets = Some(Box::new([
                None, None, None, None, top, right, bottom, left, None,
            ]));
        }
        if rng.int31n(4) == 0 {
            let position = [14, 2, 17, 11, 5][rng.int31n(5)];
            body.caption = Some((
                position,
                Label {
                    text: "l".into(),
                    width: 10.0 + draw(rng, 100),
                    height: 10.0 + draw(rng, 30),
                },
            ));
        }
        if rng.int31n(12) == 0 {
            body.fixed = Some(point(10.0 * draw(rng, 5), 10.0 * draw(rng, 5)));
        }
        bodies.push(body);
    }
    for slot in (0..count).rev() {
        if bodies[slot].children.is_empty() {
            bodies[slot].position = on_grid(rng);
            continue;
        }
        let [mut x, mut y, mut right, mut bottom] = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for &child in &bodies[slot].children {
            let child = &bodies[child];
            x = x.min(child.position.x);
            y = y.min(child.position.y);
            right = right.max(child.position.x + child.width);
            bottom = bottom.max(child.position.y + child.height);
        }
        let mut padding = 10.0 + 10.0 * draw(rng, 3);
        if rng.int31n(6) == 0 {
            padding = -5.0;
        }
        let body = &mut bodies[slot];
        body.position = point(x - padding, y - padding);
        body.width = right - x + 2.0 * padding;
        body.height = bottom - y + 2.0 * padding;
        if rng.int31n(8) == 0 {
            body.position = on_grid(rng);
        }
    }
    let mut endpoints = Vec::new();
    let mut minimum = Vec::new();
    for _ in 0..rng.int31n(2 * count) {
        let [a, b] = std::array::from_fn(|_| rng.int31n(count));
        if a != b {
            endpoints.push([a, b]);
            minimum.push(if rng.int31n(3) == 0 {
                [20.0 + draw(rng, 100), 20.0 + draw(rng, 100)]
            } else {
                [0.0; 2]
            });
        }
    }
    let mut shared = None;
    if rng.int31n(10) == 0 {
        let [a, b] = std::array::from_fn(|_| rng.int31n(count));
        if a != b && bodies[a].children.is_empty() && bodies[b].children.is_empty() {
            bodies[b].position = bodies[a].position;
            shared = Some([a, b]);
        }
    }
    if rng.int31n(20) == 0 {
        let victim = rng.int31n(count);
        if bodies[victim].children.is_empty() {
            bodies[victim].position.x = f64::NAN;
            if shared.is_some_and(|slots| slots.contains(&victim)) {
                shared = None;
            }
        }
    }
    let has_group = rng.int31n(10) == 0;
    let mut graph = arena(count + usize::from(has_group) * 3, &endpoints);
    let root = graph.root();
    graph.containers_mut(root).clear();
    for (slot, body) in bodies.into_iter().enumerate() {
        let state = &mut graph.node_state[slot];
        state.top_left = Some(body.position);
        state.is_container = !body.children.is_empty();
        state.source_shape_is_unset = true;
        state.margin = body.margin;
        state.raw_loop_offsets = body.loop_offsets;
        let node = &mut graph.ordered_graph.nodes[slot];
        node.height = body.height;
        node.width = body.width;
        node.parent = body.parent;
        node.children = body.children;
        node.fixed_top_left = body.fixed;
        if let Some((position, label)) = body.caption {
            node.label = Some(label);
            graph.set_decoration_positions(slot, Some(position), None);
        }
        graph
            .containers_mut(root)
            .entry(body.parent)
            .or_default()
            .push(slot);
    }
    for (edge, [width, height]) in graph.ordered_graph.edges.iter_mut().zip(minimum) {
        edge.min_width = width;
        edge.min_height = height;
        edge.target_arrow = false;
    }
    if let Some([a, b]) = shared {
        graph.node_state[a].shared_top_left = Some((a, graph.node_state[a].position_identity));
        graph.node_state[b].shared_top_left = Some((a, graph.node_state[b].position_identity));
    }
    if has_group {
        let position = on_grid(rng);
        let vessel = count;
        let members = vec![count + 1, count + 2];
        graph.view_mut(root).nodes.truncate(count + 1);
        graph
            .containers_mut(root)
            .entry(None)
            .or_default()
            .push(vessel);
        for (i, [width, height]) in [[10.0, 10.0], [30.0, 30.0], [40.0, 20.0]]
            .into_iter()
            .enumerate()
        {
            let slot = count + i;
            graph.node_state[slot].top_left = Some(position);
            graph.node_state[slot].source_shape_is_unset = true;
            let body = &mut graph.ordered_graph.nodes[slot];
            body.id = i64::try_from(1000 + i).unwrap();
            body.width = width;
            body.height = height;
        }
        if rng.int31n(2) == 0 {
            let cluster = ClusterId(0);
            graph.node_state[vessel].is_cluster_vessel = true;
            for &slot in &members {
                graph.node_state[slot].cluster = Some(cluster);
            }
            graph.cluster_records.push(ClusterView {
                owner: Some(root),
                vessel: Some(vessel),
                nodes: members,
                arrangement: Some(Arrangement::Row),
                desired_arrangement: Some(Arrangement::Row),
                padding: 10.0,
                ..ClusterView::default()
            });
            graph.clusters_mut(root).insert(vessel, cluster);
        } else {
            let sequence = SequenceId(0);
            for &slot in &members {
                graph.node_state[slot].sequence = Some(sequence);
            }
            graph.sequence_records.push(SequenceView {
                owner: Some(root),
                vessel: Some(vessel),
                nodes: members,
                ..SequenceView::default()
            });
            graph.sequences_mut(root).insert(vessel, sequence);
        }
        graph.sync_transaction_groups(root).unwrap();
    }
    graph
}

enum Movement {
    Translation(Point),
    Absolute(Vec<Point>),
}

fn trial(graph: &GraphArena, rng: &mut GoRand) -> (Movement, Vec<usize>, Vec<Point>) {
    let view = graph.root();
    let mut moving = Vec::new();
    let mut positions = Vec::new();
    if rng.int31n(2) == 0 {
        for &node in &graph.view(view).nodes {
            if graph.node_state[node].top_left.is_some() && rng.int31n(3) == 0 {
                moving.push(node);
            }
        }
        let mut delta = point(40.0 * (draw(rng, 21) - 10.0), 40.0 * (draw(rng, 21) - 10.0));
        if rng.int31n(5) == 0 {
            delta.x += 0.25;
        }
        for &node in &moving {
            let origin = graph.node_state[node].top_left.unwrap();
            positions.push(point(origin.x + delta.x, origin.y + delta.y));
        }
        (Movement::Translation(delta), moving, positions)
    } else {
        let mut targets = Vec::new();
        for &node in &graph.view(view).nodes {
            let state = &graph.node_state[node];
            if let Some(mut origin) = state.top_left
                && graph
                    .containers(view)
                    .get(&Some(node))
                    .is_none_or(Vec::is_empty)
                && !state.is_cluster_vessel
                && rng.int31n(4) == 0
            {
                let target = on_grid(rng);
                if origin != target {
                    let delta = point(target.x - origin.x, target.y - origin.y);
                    if delta != point(0.0, 0.0) {
                        origin.x += delta.x;
                        origin.y += delta.y;
                    }
                }
                targets.push(target);
                moving.push(node);
                positions.push(origin);
            }
        }
        (Movement::Absolute(targets), moving, positions)
    }
}

#[test]
fn source_placement_prefilter_proves_rejection_across_random_histories() {
    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    let mut totals = [0, 0, 0];
    for seed in 1..=3000 {
        let mut rng = GoRand::new(seed);
        let mut graph = prefilter_graph(&mut rng);
        let root = graph.root();
        let profile = rng.int31n(4);
        let options = PlacementTransactionOptions {
            ignore_container_escape: profile < 2,
            affect_containers: profile >= 2,
            stable_structure: profile == 3,
        };
        let mut guard = WorkGuard::new(cancellation, "Transaction", MAX_ENGINE_WORK_UNITS).unwrap();
        let Ok(mut transaction) =
            graph.begin_placement_transaction_with_routes(root, options, profile == 1, &mut guard)
        else {
            record(&format!("history {seed}"), json!([0, 0, 0]));
            continue;
        };
        let mut counts = [0, 0, 0];
        for step in 0..12 {
            match rng.int31n(10) {
                0 => {
                    let _ = transaction.update_state(&mut graph, &mut guard);
                }
                1 if !options.stable_structure && graph.view(root).nodes.len() > 1 => {
                    let len = graph.view(root).nodes.len();
                    let [a, b] = std::array::from_fn(|_| rng.int31n(len));
                    graph.view_mut(root).nodes.swap(a, b);
                    if rng.int31n(2) == 0 {
                        let _ = transaction.update_state(&mut graph, &mut guard);
                    }
                }
                2 => transaction.rollback(&mut graph),
                _ => {}
            }
            let (movement, moving, positions) = trial(&graph, &mut rng);
            if moving.is_empty() {
                continue;
            }
            counts[0] += 1;
            let predicted = transaction.placement_rejected(&graph, &moving, &positions);
            let result = transaction.commit(&mut graph, cancellation, &mut guard, |graph, _| {
                match movement {
                    Movement::Translation(delta) => {
                        for &node in &moving {
                            graph.translate_node_position(node, delta)?;
                        }
                    }
                    Movement::Absolute(targets) => {
                        for (&node, to) in moving.iter().zip(targets) {
                            graph.move_node_to(node, to)?;
                        }
                    }
                }
                Ok(PlacementCandidate::Accepted)
            });
            if predicted {
                assert_eq!(
                    result,
                    Ok(PlacementCandidate::Rejected),
                    "seed {seed} step {step} profile {profile}"
                );
                counts[2] += 1;
            }
            if result == Ok(PlacementCandidate::Rejected) {
                counts[1] += 1;
            }
            if result == Ok(PlacementCandidate::Accepted) {
                match rng.int31n(3) {
                    0 => transaction.rollback(&mut graph),
                    1 => {
                        let _ = transaction.update_state(&mut graph, &mut guard);
                    }
                    _ => {}
                }
            }
        }
        for (slot, count) in counts.into_iter().enumerate() {
            totals[slot] += count;
        }
        record(&format!("history {seed}"), json!(counts));
    }
    assert!(totals[2] >= totals[0] / 10, "prediction counts {totals:?}");
    assert_eq!(totals, [32_476, 27_720, 15_098]);
    record("histories", json!(totals));
}
