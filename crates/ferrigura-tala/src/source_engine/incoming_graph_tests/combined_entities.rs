// SPDX-License-Identifier: MPL-2.0
// Source case: D2 b463ea5, internal/engine/subgraph_integration_test.go.

use serde_json::{Value, json};

use super::{GraphArena, SourceStartup, decode, transaction_work};
use crate::layout_graph::source_views::ViewId;
use crate::limits::Cancellation;
use crate::source_engine::{pipeline, stage_error};

fn independently_laid_out_graph(ids: &[i64]) -> GraphArena {
    let nodes: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(index, id)| {
            json!({
                "id": id,
                "width": if index == 0 { 5 } else { 2 },
                "height": 5,
                "shapeType": "",
            })
        })
        .collect();
    let edges: Vec<_> = ids
        .iter()
        .enumerate()
        .skip(1)
        .map(|(index, id)| {
            json!({
                "id": -i64::try_from(index).unwrap(),
                "originalId": 0,
                "from": ids[0],
                "to": id,
                "points": [],
            })
        })
        .collect();
    let input = json!({ "nodes": nodes, "edges": edges, "containers": { "0": ids } });
    let mut pipeline = SourceStartup::new(decode(&serde_json::to_vec(&input).unwrap()), 1);
    let mut transactions = transaction_work(Cancellation::None).unwrap();
    pipeline::run_stages(&mut pipeline, None, &mut transactions, None)
        .map_err(stage_error)
        .unwrap();
    transactions.finish().unwrap();
    pipeline.arena
}

// The single-edge component has no inactive or grouped records to rebind.
// Preserve its laid-out nodes, edges, and route in the shared slot arena.
fn append_single_edge_component(arena: &mut GraphArena, component: GraphArena) -> ViewId {
    let source = component.root();
    let view = arena.new_view();
    assert_eq!(component.view(source).nodes, [0, 1]);
    assert_eq!(component.view(source).edges, [0]);
    assert_eq!(component.containers(source).len(), 1);
    assert_eq!(component.containers(source)[&None], [0, 1]);
    assert!(component.clusters(source).is_empty());
    assert!(component.sequences(source).is_empty());
    assert!(component.trees(source).is_empty());
    assert!(component.hubs(source).is_empty());
    assert!(component.directions(source).is_empty());
    let node_offset = arena.ordered_graph.nodes.len();
    let edge_slot = arena.ordered_graph.edges.len();
    let mut nodes = component.ordered_graph.nodes;
    assert_eq!(nodes.len(), 2);
    for (index, node) in nodes.iter_mut().enumerate() {
        node.input_index = node_offset + index;
        assert_eq!(node.incident_edges, [0]);
        node.incident_edges[0] = edge_slot;
    }
    let [mut edge] = component.ordered_graph.edges.try_into().unwrap();
    edge.from += node_offset;
    edge.to += node_offset;
    arena.ordered_graph.nodes.extend(nodes);
    arena.ordered_graph.edges.push(edge);
    for mut state in component.node_state {
        assert!(state.shared_top_left.is_none());
        assert!(state.cluster.is_none());
        assert!(state.hierarchy.is_none());
        assert!(state.sequence.is_none());
        assert!(state.herd.is_none());
        assert!(state.nears.is_empty());
        state.graph = Some(view);
        arena.node_state.push(state);
    }
    let nodes = vec![node_offset, node_offset + 1];
    arena.view_mut(view).nodes.clone_from(&nodes);
    arena.view_mut(view).edges.push(edge_slot);
    arena.containers_mut(view).insert(None, nodes);
    for (_, route) in component.edge_routes {
        arena.edge_routes.insert(edge_slot, route);
    }
    for (_, label) in component.edge_labels {
        arena.edge_labels.insert(edge_slot, label);
    }
    view
}

fn observe_entities(phase: &str, arena: &GraphArena, view: ViewId) {
    let graph = arena.view(view);
    let nodes: Vec<Value> = graph
        .nodes
        .iter()
        .map(|&slot| {
            let node = &arena.ordered_graph.nodes[slot];
            let position = arena.node_state[slot].top_left.unwrap();
            json!({ "ID": node.id, "Box": [position.x, position.y, node.width, node.height] })
        })
        .collect();
    let edges: Vec<Value> = graph.edges.iter().map(|&slot| {
        let edge = &arena.ordered_graph.edges[slot];
        let points: Vec<_> = arena.edge_routes[&slot].iter().map(|point| [point.x, point.y]).collect();
        json!({ "From": arena.ordered_graph.nodes[edge.from].id, "To": arena.ordered_graph.nodes[edge.to].id, "Points": points })
    }).collect();
    println!(
        "TALA_SOURCE_COMBINE_ENTITIES {}",
        json!([
            phase,
            nodes,
            edges,
            arena.containers(view).len(),
            arena.clusters(view).len(),
            arena.sequences(view).len(),
            arena.trees(view).len(),
            arena.hubs(view).len(),
        ])
    );
}

#[test]
fn source_combine_preserves_entities_from_two_independent_layouts() {
    let mut arena = independently_laid_out_graph(&[1, 2, 3]);
    let first = arena.root();
    let second = append_single_edge_component(&mut arena, independently_laid_out_graph(&[4, 5]));
    observe_entities("first", &arena, first);
    observe_entities("second", &arena, second);

    let master = arena.new_view();
    let combined = arena
        .combine_subgraphs(master, &[first, second], &[], Cancellation::None)
        .unwrap();
    let result = arena.view(combined);
    assert_eq!(
        result.nodes.len(),
        arena.view(first).nodes.len() + arena.view(second).nodes.len()
    );
    assert_eq!(
        result.edges.len(),
        arena.view(first).edges.len() + arena.view(second).edges.len()
    );
    assert!(
        result
            .nodes
            .iter()
            .all(|&slot| arena.node_state[slot].graph == Some(combined))
    );
    observe_entities("combined", &arena, combined);
}
