// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{swap,stages}.go.

use std::cell::Cell;

use super::super::{TreeId, TreeView, tests::arena};
use super::*;
use crate::Point;
use crate::fast_hash::FastHashMap;
use crate::layout_graph::{Direction, Label};
use crate::limits::{CancelReason, Cancellation, WorkGuard};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    name: String,
    bodies: Vec<[f64; 4]>,
    edges: Vec<[usize; 2]>,
    parents: Option<Vec<i32>>,
    fixed: Option<Vec<usize>>,
    trees: Option<Vec<usize>>,
    direction: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResultRow {
    fixture: usize,
    one_pass: bool,
    stop: usize,
    signal: bool,
    changed: bool,
    canceled: bool,
    polls: usize,
    work: i64,
    cell: f64,
    turn: String,
    crossing: String,
    geometry: Vec<[f64; 4]>,
    trees: Option<Vec<String>>,
}

impl Case {
    fn arena(&self) -> GraphArena {
        let mut arena = arena(self.bodies.len(), &self.edges);
        let root = arena.root();
        for (slot, &[x, y, width, height]) in self.bodies.iter().enumerate() {
            let node = &mut arena.ordered_graph.nodes[slot];
            node.width = width;
            node.height = height;
            arena.node_state[slot].top_left = Some(Point { x, y });
        }
        if let Some(parents) = &self.parents {
            arena.containers_mut(root).clear();
            for (slot, &parent) in parents.iter().enumerate() {
                let parent = usize::try_from(parent).ok();
                arena.ordered_graph.nodes[slot].parent = parent;
                arena
                    .containers_mut(root)
                    .entry(parent)
                    .or_default()
                    .push(slot);
                if let Some(parent) = parent {
                    arena.node_state[parent].is_container = true;
                    arena.ordered_graph.nodes[parent].children.push(slot);
                }
            }
        }
        for (i, edge) in arena.ordered_graph.edges.iter_mut().enumerate() {
            if i % 5 == 3 {
                edge.label = Some(Label {
                    text: "caption".into(),
                    width: 34.0,
                    height: 13.0,
                });
            }
        }
        for &slot in self.fixed.iter().flatten() {
            arena.ordered_graph.nodes[slot].fixed_top_left = arena.node_state[slot].top_left;
        }
        if let Some(trees) = &self.trees {
            let mut index = FastHashMap::default();
            for &node in trees {
                let id = TreeId(arena.tree_records.len());
                arena.tree_records.push(TreeView {
                    node,
                    parent: None,
                    children: Default::default(),
                    sentinel_edge: None,
                    orientation: Some(Direction::Left),
                });
                index.insert(node, id);
            }
            arena.replace_node_to_tree(root, index);
        }
        let direction = match self.direction.as_str() {
            "right" => Direction::Right,
            "bottom" => Direction::Bottom,
            _ => panic!("unknown fixture {}", self.direction),
        };
        arena.directions_mut(root).insert(None, direction);
        arena
    }
}

#[test]
fn source_swap_passes_and_stage_match_pinned_geometry_cancellation_and_work() {
    #[derive(serde::Deserialize)]
    struct Oracle {
        inputs: Vec<Case>,
        rows: Vec<ResultRow>,
    }
    let oracle: Oracle = serde_json::from_str(include_str!("testdata/stage.json")).unwrap();
    let mut mismatch = Vec::new();
    for receipt in oracle.rows {
        let input = &oracle.inputs[receipt.fixture];
        let mut arena = input.arena();
        let root = arena.root();
        let checks = Cell::new(0);
        let check = || {
            checks.set(checks.get() + 1);
            (receipt.stop != 0 && checks.get() >= receipt.stop).then_some(CancelReason::Cancelled)
        };
        let context = if receipt.signal {
            Cancellation::Signal(&check)
        } else {
            Cancellation::Poll(&check)
        };
        let mut work = WorkGuard::new(
            context,
            "observed",
            crate::limits::MAX_ENGINE_WORK_UNITS * 1000,
        )
        .unwrap();
        let changed = if receipt.one_pass {
            arena.compute_cell_size(root);
            arena.source_swap_optimize(root, context, &mut work)
        } else {
            arena
                .source_swap_stuff(root, None, context, &mut work)
                .map(|()| false)
        };
        let geometry = arena
            .ordered_graph
            .nodes
            .iter()
            .zip(&arena.node_state)
            .map(|(node, state)| {
                let top_left = state.top_left.expect("source case positioned");
                [top_left.x, top_left.y, node.width, node.height]
            })
            .collect::<Vec<_>>();
        let tree_changes: Vec<_> = arena
            .tree_records
            .iter()
            .map(|tree| match tree.orientation {
                Some(Direction::Left) => "Left",
                Some(Direction::Right) => "Right",
                other => panic!("unexpected tree axis {other:?}"),
            })
            .collect();
        assert_eq!(
            tree_changes,
            receipt.trees.as_deref().unwrap_or_default(),
            "{} stop={} signal={}",
            input.name,
            receipt.stop,
            receipt.signal
        );
        let expected_change = if receipt.canceled {
            Err(Error::Cancelled)
        } else {
            Ok(receipt.changed)
        };
        let header = format!(
            "{} pass={} stop={} signal={}",
            input.name, receipt.one_pass, receipt.stop, receipt.signal
        );
        if changed != expected_change
            || geometry != receipt.geometry
            || !receipt.signal && checks.get() != receipt.polls
            || work.used() != receipt.work
            || arena.view(root).cell_size != receipt.cell
            || format!("{:016x}", arena.view(root).routing_costs().turn.to_bits()) != receipt.turn
            || format!(
                "{:016x}",
                arena.view(root).routing_costs().crossing.to_bits()
            ) != receipt.crossing
        {
            mismatch.push(format!("{header}: status {changed:?}/{expected_change:?}, geometry {}/{}, work {}/{}, polls {}/{}, cell {}/{}, turn {:016x}/{}, crossing {:016x}/{}",
                serde_json::to_string(&geometry).unwrap(), serde_json::to_string(&receipt.geometry).unwrap(),
                work.used(),receipt.work,checks.get(),receipt.polls,arena.view(root).cell_size,receipt.cell,
                arena.view(root).routing_costs().turn.to_bits(),receipt.turn,arena.view(root).routing_costs().crossing.to_bits(),receipt.crossing,
            ));
        }
    }
    assert!(
        mismatch.is_empty(),
        "{} mismatches\n{}",
        mismatch.len(),
        mismatch.join("\n")
    );
}
