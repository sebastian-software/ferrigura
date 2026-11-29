// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/{engine,hierarchy}/fixed_hierarchy_correctness_test.go.

use serde::Serialize;

use super::{
    Discovery, PlacementOptions, candidates, place_nodes_in_hierarchy, preprocess_hierarchies,
    stage,
};
use crate::go_rand::GoRand;
use crate::layout_graph::{
    LayoutEdge, LayoutGraph, LayoutNode, Shape,
    source_views::{GraphArena, HierarchyId, HierarchyView},
};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::{Error, Point};

const TRANSACTION_WORK_LIMIT: i64 = 1_000_000_000;

#[derive(Clone, Copy)]
enum Scenario {
    FixedMember,
    ForcedPeer,
    AutomaticPeer,
}

impl Scenario {
    fn name(self) -> &'static str {
        match self {
            Self::FixedMember => "fixed-member",
            Self::ForcedPeer => "forced-peer",
            Self::AutomaticPeer => "automatic-peer",
        }
    }
}

#[derive(Serialize)]
struct Capture {
    name: &'static str,
    stages: Vec<Vec<Node>>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    id: i64,
    position: Option<[f64; 2]>,
    dimensions: [f64; 2],
    fixed_top_left: Option<[f64; 2]>,
    rank: Option<usize>,
    members: Vec<i64>,
    owned: bool,
    adjacency: Vec<[i64; 2]>,
}

/// Runs the engine and hierarchy entry points on the named fixed-node cases.
/// # Errors
/// Returns an error if the actual hierarchy stages fail.
pub fn source_fixed_hierarchy_checkpoints() -> Result<impl Serialize, Error> {
    [
        Scenario::FixedMember,
        Scenario::ForcedPeer,
        Scenario::AutomaticPeer,
    ]
    .into_iter()
    .map(run)
    .collect::<Result<Vec<_>, _>>()
}

fn run(case: Scenario) -> Result<Capture, Error> {
    let mut arena = fixture(case);
    let view = arena.root();
    let mut stages = vec![capture(&arena)];
    let mut discovery = Discovery::default();
    let mut random = GoRand::new(1);
    if matches!(case, Scenario::FixedMember) {
        let mut work = WorkGuard::new(
            Cancellation::None,
            "AutolayoutTransactions",
            TRANSACTION_WORK_LIMIT,
        )
        .map_err(WorkError::into_layout_error)?;
        preprocess_hierarchies(
            &mut arena,
            view,
            &mut discovery,
            &mut random,
            Cancellation::None,
            &mut work,
        )?;
    } else {
        let eligible = candidates(&arena, view);
        discovery.assign(&mut arena, view, None, &eligible, Cancellation::None)?;
        if matches!(case, Scenario::ForcedPeer) {
            stages.push(capture(&arena));
            let mut work = WorkGuard::new(
                Cancellation::None,
                "PlaceHierarchiesTransactions",
                TRANSACTION_WORK_LIMIT,
            )
            .map_err(WorkError::into_layout_error)?;
            stage::place(
                &mut arena,
                view,
                &mut random,
                Cancellation::None,
                &mut work,
                |arena, view, random, cancellation, work| {
                    place_nodes_in_hierarchy(
                        arena,
                        view,
                        random,
                        cancellation,
                        work,
                        PlacementOptions::default(),
                    )
                },
            )?;
        }
    }
    stages.push(capture(&arena));
    Ok(Capture {
        name: case.name(),
        stages,
    })
}

fn fixture(case: Scenario) -> GraphArena {
    let (ids, edges): (&[i64], &[[usize; 2]]) = match case {
        Scenario::FixedMember => (&[1, 2, 3], &[[0, 1], [1, 2]]),
        Scenario::ForcedPeer => (&[1, 2, 3, 10], &[[0, 1], [1, 2]]),
        Scenario::AutomaticPeer => (
            &[1, 2, 3, 4, 5, 6, 7, 8, 20],
            &[[0, 2], [1, 3], [2, 4], [3, 5], [2, 5], [4, 6], [5, 7]],
        ),
    };
    let mut records: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(slot, &id)| LayoutNode {
            id,
            input_index: slot,
            absolute_id: String::new(),
            parent: None,
            children: Vec::new(),
            incident_edges: Vec::new(),
            direction: None,
            shape: Shape::Square,
            width: 40.0,
            height: 30.0,
            label: None,
            desired_width: None,
            desired_height: None,
            fixed_top_left: None,
            packing_decoration: Default::default(),
        })
        .collect();
    let edges = edges
        .iter()
        .enumerate()
        .map(|(slot, &[from, to])| {
            records[from].incident_edges.push(slot);
            records[to].incident_edges.push(slot);
            LayoutEdge {
                id: 0,
                absolute_id: String::new(),
                from,
                to,
                source_arrow: false,
                target_arrow: true,
                reversed_for_layout: false,
                min_width: 0.0,
                min_height: 0.0,
                label: None,
                is_curve: false,
                border_radius: None,
            }
        })
        .collect();
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: (0..records.len()).collect(),
        nodes: records,
        edges,
    });
    let root = arena.root();
    arena.view_mut(root).is_root_hierarchy = matches!(case, Scenario::ForcedPeer);
    let (fixed, origin) = if matches!(case, Scenario::FixedMember) {
        for (index, node) in arena.node_state.iter_mut().enumerate() {
            let shift = index as f64;
            node.top_left = Some(Point {
                x: 100.0 + shift * 130.0,
                y: 400.0 - shift * 70.0,
            });
            node.hierarchy = Some(HierarchyId(0));
        }
        arena.hierarchy_records.push(HierarchyView {
            levels: (0..3).map(|rank| (rank, rank)).collect(),
            level_count: 0,
        });
        (1, Point { x: 230.0, y: 330.0 })
    } else {
        (ids.len() - 1, Point { x: 700.0, y: 350.0 })
    };
    arena.node_state[fixed].top_left = Some(origin);
    arena.ordered_graph.nodes[fixed].fixed_top_left = Some(origin);
    arena
}

fn capture(arena: &GraphArena) -> Vec<Node> {
    let point = |point: Point| [point.x, point.y];
    let root = arena.root();
    let id = |slot: usize| arena.ordered_graph.nodes[slot].id;
    arena
        .view(root)
        .nodes
        .iter()
        .map(|&slot| {
            let body = &arena.ordered_graph.nodes[slot];
            let state = &arena.node_state[slot];
            let membership = state.hierarchy.map(|id| &arena.hierarchy_records[id.0]);
            let mut members: Vec<_> = membership
                .into_iter()
                .flat_map(|group| group.levels.keys().copied())
                .map(id)
                .collect();
            members.sort_unstable();
            Node {
                id: body.id,
                position: state.top_left.map(point),
                dimensions: [body.width, body.height],
                fixed_top_left: body.fixed_top_left.map(point),
                rank: membership.map(|group| group.levels[&slot]),
                members,
                owned: state.graph == Some(root),
                adjacency: body
                    .incident_edges
                    .iter()
                    .map(|&edge| {
                        let record = &arena.ordered_graph.edges[edge];
                        [id(record.from), id(record.to)]
                    })
                    .collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hierarchy_stage_does_not_move_fixed_member() {
        let result = run(Scenario::FixedMember).unwrap();
        assert_eq!(result.stages[0][1].position, Some([230.0, 330.0]));
        assert_eq!(result.stages[0][1].rank, Some(1));
        assert_eq!(result.stages[1][1].position, result.stages[0][1].position);
        assert!(result.stages[1].iter().all(|node| node.rank.is_none()));
    }

    #[test]
    fn assign_node_hierarchy_keeps_unrelated_forced_component() {
        let result = run(Scenario::ForcedPeer).unwrap();
        for node in &result.stages[1][..3] {
            assert_eq!(node.members, [1, 2, 3]);
        }
        assert_eq!(result.stages[1][3].rank, None);
        assert_eq!(result.stages[2][3].position, result.stages[0][3].position);
        assert!(
            result.stages[2][..3]
                .iter()
                .all(|node| node.position.is_some())
        );
    }

    #[test]
    fn assign_node_hierarchy_keeps_unrelated_automatic_component() {
        let result = run(Scenario::AutomaticPeer).unwrap();
        for node in &result.stages[1][..8] {
            assert_eq!(node.members, (1..=8).collect::<Vec<_>>());
        }
        assert_eq!(result.stages[1][8].rank, None);
    }
}
