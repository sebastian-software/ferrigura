// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/graph_assertions_test.go.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::Value;

use super::GraphArena;
use crate::layout_graph::bounds::fixed_bounding_box_values;
use crate::layout_graph::geometry::boxes_overlap;
use crate::layout_graph::source_trees::source_fixture;
use crate::node_shape::D2ShapeKind;

#[derive(Deserialize)]
struct Case {
    test: String,
    accepted: bool,
    start: Option<PinnedGraph>,
    result: PinnedGraph,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PinnedGraph {
    graph: Value,
    shape_types: Vec<(i64, String)>,
}

impl PinnedGraph {
    fn arena(mut self) -> GraphArena {
        let nodes = self.graph["nodes"].as_array_mut().unwrap();
        let order: Vec<_> = nodes
            .iter()
            .map(|node| node["id"].as_i64().unwrap())
            .collect();
        let mut seen = HashSet::new();
        // Go AddNewNodeToContainer can register an already present pointer.
        nodes.retain(|node| seen.insert(node["id"].as_i64().unwrap()));
        type Container = (Option<i64>, Vec<i64>);
        let containers: Vec<Container> =
            serde_json::from_value(self.graph["containers"].take()).unwrap();
        self.graph["containers"] = Value::Array(Vec::new());
        let mut arena = source_fixture(&serde_json::from_value(self.graph).unwrap()).unwrap();
        let root = arena.root();
        let slots: std::collections::HashMap<_, _> = arena
            .ordered_graph
            .nodes
            .iter()
            .enumerate()
            .map(|(slot, node)| (node.id, slot))
            .collect();
        arena.view_mut(root).nodes = order.into_iter().map(|id| slots[&id]).collect();
        *arena.containers_mut(root) = containers
            .into_iter()
            .map(|(owner, children)| {
                (
                    owner.map(|id| slots[&id]),
                    children.into_iter().map(|id| slots[&id]).collect(),
                )
            })
            .collect();
        for (id, shape) in self.shape_types {
            arena.node_state[slots[&id]].source_shape = D2ShapeKind::from_type_name(&shape);
        }
        arena
    }
}

fn check_overlap(arena: &GraphArena) -> bool {
    let nodes = &arena.view(arena.root()).nodes;
    for (index, &first) in nodes.iter().enumerate() {
        for &second in &nodes[index + 1..] {
            let first_sequence = arena.node_state[first].sequence;
            if first_sequence.is_some() && first_sequence == arena.node_state[second].sequence {
                continue;
            }
            if arena.is_descendant_of(first, second) || arena.is_descendant_of(second, first) {
                continue;
            }
            let first = arena.node_box(first).unwrap().unwrap();
            let second = arena.node_box(second).unwrap().unwrap();
            if boxes_overlap(first, second, 0.0) {
                return false;
            }
        }
    }
    true
}

fn check_containers(start: &GraphArena, result: &GraphArena) -> bool {
    let start_containers = start.containers(start.root());
    let result_containers = result.containers(result.root());
    if start_containers.len() != result_containers.len() {
        return false;
    }
    let result_node = |slot: usize| {
        let id = start.ordered_graph.nodes[slot].id;
        result
            .view(result.root())
            .nodes
            .iter()
            .copied()
            .find(|&slot| result.ordered_graph.nodes[slot].id == id)
    };
    start_containers.iter().all(|(&container, children)| {
        let result_container = container.and_then(result_node);
        if container.is_some() && result_container.is_none() {
            return false;
        }
        let Some(result_children) = result_containers.get(&result_container) else {
            return false;
        };
        if children.len() != result_children.len() {
            return false;
        }
        // A nil ancestor is reached by every finite parent chain in Go.
        let Some((container, result_container)) = container.zip(result_container) else {
            return true;
        };
        let outer = result.node_box(result_container).unwrap().unwrap();
        children.iter().all(|&child| {
            let mapped = result_node(child);
            if start.is_descendant_of(child, container)
                != mapped.is_some_and(|slot| result.is_descendant_of(slot, result_container))
            {
                return false;
            }
            mapped.is_some_and(|slot| {
                let inner = result.node_box(slot).unwrap().unwrap();
                inner.x >= outer.x
                    && inner.y >= outer.y
                    && inner.right() <= outer.right()
                    && inner.bottom() <= outer.bottom()
            })
        })
    })
}

fn check_container_sizes(arena: &GraphArena) -> bool {
    arena
        .containers(arena.root())
        .iter()
        .all(|(&container, children)| {
            let Some(container) = container else {
                return true;
            };
            let body = &arena.ordered_graph.nodes[container];
            let kind = arena.source_shape_kind(container);
            let (first, last) =
                fixed_bounding_box_values(children, |slot| arena.bounds_node(slot)).unwrap();
            let (outer_first, outer_last) =
                fixed_bounding_box_values(&[container], |slot| arena.bounds_node(slot)).unwrap();
            let dx = body.width / 2.0;
            let dy = body.height / 2.0;
            let overflow = [
                (first.x - outer_first.x).abs() > dx,
                (last.x - outer_last.x).abs() > dx,
                (first.y - outer_first.y).abs() > dy,
                (last.y - outer_last.y).abs() > dy
                    && !matches!(kind, D2ShapeKind::Person | D2ShapeKind::Document),
            ]
            .into_iter()
            .filter(|&side| side)
            .count();
            let allowed = if kind == D2ShapeKind::Cloud {
                1
            } else if kind.aspect_ratio_one() {
                2
            } else {
                0
            };
            overflow <= allowed
        })
}

fn replay(name: &str, count: usize, check: impl Fn(Option<GraphArena>, GraphArena) -> bool) {
    let rows: Vec<Case> =
        serde_json::from_str(include_str!("testdata/engine-graph-checks.json")).unwrap();
    let rows: Vec<_> = rows.into_iter().filter(|row| row.test == name).collect();
    assert_eq!(rows.len(), count);
    for (index, row) in rows.into_iter().enumerate() {
        let accepted = check(row.start.map(PinnedGraph::arena), row.result.arena());
        assert_eq!(accepted, row.accepted, "{name} observation {index}");
    }
}

#[test]
fn engine_graph_assertion_checks_exact_overlap_and_ancestor_exceptions() {
    replay("TestCheckOverlap", 6, |_, arena| check_overlap(&arena));
}

#[test]
fn engine_graph_assertion_checks_container_members_and_enclosure() {
    replay("TestCheckContainers", 10, |start, result| {
        check_containers(&start.unwrap(), &result)
    });
}

#[test]
fn engine_graph_assertion_checks_container_size_and_shape_allowances() {
    replay("TestCheckContainerSizes", 3, |_, arena| {
        check_container_sizes(&arena)
    });
}
