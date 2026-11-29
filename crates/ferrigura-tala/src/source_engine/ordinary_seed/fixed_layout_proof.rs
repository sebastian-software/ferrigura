// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, fixed_hierarchy_test.go.

#[cfg(test)]
use serde::Deserialize;
use serde::Serialize;

use super::{SeedTrials, project_selection, refine_selection, run_local_seeds};
use crate::layout_graph::{AuthoredObjectConstraints, LayoutGraph, source_views::GraphArena};
use crate::limits::Cancellation;
use crate::seed_selection::SeedPlan;
use crate::source_engine::projection::SourceLayoutBindings;
use crate::{Edge, Error, Graph, Node, Options};

#[derive(Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(Deserialize))]
struct Geometry {
    nodes: Vec<[f64; 4]>,
    edges: Vec<Vec<[f64; 2]>>,
}

/// Runs the source seed selection and result projection on the named fixed hierarchy case.
/// # Errors
/// Returns an error if authored constraints, seed layout or final projection fail.
pub fn source_fixed_layout_checkpoint() -> Result<impl Serialize, Error> {
    run()
}

fn run() -> Result<Geometry, Error> {
    let graph = fixture();
    let layout = LayoutGraph::translate(&graph)?;
    let bindings = SourceLayoutBindings::new(&graph, &layout)?;
    let mut arena = GraphArena::from_layout_graph(layout);
    let root = arena.root();
    arena.view_mut(root).is_root_hierarchy = true;
    let objects: Vec<_> = graph
        .nodes
        .iter()
        .map(|node| AuthoredObjectConstraints {
            id: node.id.clone(),
            top: (node.id == "fixed").then(|| "350".to_owned()),
            left: (node.id == "fixed").then(|| "700".to_owned()),
            ..AuthoredObjectConstraints::default()
        })
        .collect();
    arena
        .apply_source_object_constraints(&objects, false, Cancellation::None)
        .map_err(|_| Error::InvalidGraph)?;
    let plan = SeedPlan::from_options(
        None,
        &Options {
            seeds: Some(vec![1]),
            max_concurrency: 1,
        },
    )
    .map_err(Error::InvalidOptions)?;
    let selected = run_local_seeds(&arena, &plan, || false, |_, _| {})?;
    let (selected, _) = refine_selection(
        super::supports_measured_route_refinement(&graph),
        super::LayoutScope::Whole {
            centered_branches: true,
        },
        &arena,
        selected,
        SeedTrials::Placement,
        Cancellation::None,
    )?;
    let geometry = project_selection(&bindings, &selected.result.candidate, Cancellation::None)?
        .into_geometry();
    let nodes = geometry
        .nodes
        .iter()
        .map(|node| [node.x, node.y, node.width, node.height])
        .collect();
    let edges = geometry
        .edges
        .iter()
        .map(|edge| edge.points.iter().map(|point| [point.x, point.y]).collect())
        .collect();
    Ok(Geometry { nodes, edges })
}

fn fixture() -> Graph {
    let nodes: Vec<_> = (b'a'..=b'h')
        .map(|id| char::from(id).to_string())
        .chain(std::iter::once("fixed".to_owned()))
        .map(|id| Node {
            id,
            parent_id: None,
            direction: None,
            is_group: false,
            shape: "rectangle".to_owned(),
            width: 80.0,
            height: 50.0,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        })
        .collect();
    let endpoints = [[0, 2], [1, 3], [2, 4], [3, 5], [2, 5], [4, 6], [5, 7]];
    let edges = endpoints
        .into_iter()
        .enumerate()
        .map(|(index, [from, to])| Edge {
            id: index.to_string(),
            source: nodes[from].id.clone(),
            target: nodes[to].id.clone(),
            source_arrow: false,
            target_arrow: true,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        })
        .collect();
    Graph {
        direction: None,
        nodes,
        edges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_keeps_forced_hierarchy_with_unrelated_fixed_node() {
        let actual = run().unwrap();
        assert_eq!(&actual.nodes[8][..2], &[700.0, 350.0]);
        let rank_y = (0..4)
            .map(|level| {
                let twins = &actual.nodes[level * 2..level * 2 + 2];
                assert_eq!(twins[0][1], twins[1][1]);
                twins[0][1]
            })
            .collect::<Vec<_>>();
        assert!(rank_y.windows(2).all(|rank| rank[0] < rank[1]));
        // Full selected geometry from the named pinned Go Layout fixture.
        let expected: Geometry =
            serde_json::from_str(include_str!("fixed-layout.expected.json")).unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn source_layout_preserves_signed_fixed_singleton_positions() {
        use crate::Point;

        let plan = SeedPlan::from_options(
            None,
            &Options {
                seeds: Some(vec![1]),
                max_concurrency: 1,
            },
        )
        .unwrap();
        for (x, y) in [(137.0, 241.0), (-137.0, -241.0)] {
            let position = Point { x, y };
            let measured = Graph {
                direction: None,
                nodes: vec![Node {
                    id: "fixed".to_owned(),
                    parent_id: None,
                    direction: None,
                    is_group: false,
                    shape: "rectangle".to_owned(),
                    width: 40.0,
                    height: 40.0,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                }],
                edges: Vec::new(),
            };
            let mut arena =
                GraphArena::from_layout_graph(LayoutGraph::translate(&measured).unwrap());
            arena.node_state[0].top_left = Some(position);
            arena.ordered_graph.nodes[0].fixed_top_left = Some(position);
            let selected = run_local_seeds(&arena, &plan, || false, |_, _| {}).unwrap();
            let output = &selected.result.candidate.workspace.arena;
            let top_left = output.node_state[0].top_left.as_ref().unwrap();
            let fixed_constraint = output.ordered_graph.nodes[0]
                .fixed_top_left
                .as_ref()
                .unwrap();
            assert_eq!(*top_left, position);
            assert_eq!(*fixed_constraint, position);
            assert!(!std::ptr::eq(top_left, fixed_constraint));
            assert!(!std::ptr::eq(
                top_left,
                arena.node_state[0].top_left.as_ref().unwrap()
            ));
            assert_eq!(arena.node_state[0].top_left, Some(position));
            assert_eq!(arena.ordered_graph.nodes[0].fixed_top_left, Some(position));
        }
    }
}
