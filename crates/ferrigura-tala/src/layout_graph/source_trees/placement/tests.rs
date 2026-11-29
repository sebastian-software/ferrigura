// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/{placement,placement_correctness,direction_order}_test.go.

use serde_json::json;

use super::*;
use crate::layout_graph::Label;
use crate::layout_graph::source_trees::{GraphArena, preprocess_trees, source_fixture};
use crate::layout_graph::source_views::{EdgeLabelState, TreeView};
use crate::limits::{Cancellation, MAX_PLACE_TREES_WORK_UNITS, WorkGuard};
use crate::route_output::Anchor;

mod atomicity;
mod whole;

pub(super) use atomicity::{observe_label_mutation, observe_layout_mutation};

type Link<'a> = (usize, usize, [&'a str; 2]);

const TRIANGLE: [&str; 2] = ["", "triangle"];
const UNDIRECTED: [&str; 2] = ["", ""];
const MIXED: [Link<'_>; 12] = [
    (0, 1, TRIANGLE),
    (2, 1, TRIANGLE),
    (3, 1, TRIANGLE),
    (4, 0, TRIANGLE),
    (4, 5, TRIANGLE),
    (4, 6, TRIANGLE),
    (0, 8, TRIANGLE),
    (8, 9, TRIANGLE),
    (8, 10, TRIANGLE),
    (0, 7, UNDIRECTED),
    (7, 11, TRIANGLE),
    (7, 12, TRIANGLE),
];
const DIRECTIONS: [Link<'_>; 6] = [
    (1, 0, TRIANGLE),
    (2, 0, TRIANGLE),
    (3, 0, TRIANGLE),
    (0, 4, TRIANGLE),
    (0, 5, TRIANGLE),
    (0, 6, TRIANGLE),
];
const DISCONNECTED: [Link<'_>; 6] = [
    (0, 1, TRIANGLE),
    (0, 2, TRIANGLE),
    (0, 3, TRIANGLE),
    (4, 5, UNDIRECTED),
    (4, 6, UNDIRECTED),
    (4, 7, UNDIRECTED),
];
const ATTACHED: [Link<'_>; 9] = [
    (0, 1, TRIANGLE),
    (1, 2, TRIANGLE),
    (2, 0, TRIANGLE),
    (0, 3, TRIANGLE),
    (3, 4, TRIANGLE),
    (3, 5, TRIANGLE),
    (1, 6, TRIANGLE),
    (6, 7, TRIANGLE),
    (6, 8, TRIANGLE),
];

fn fixture(count: usize, links: &[Link<'_>], extract_only: bool) -> GraphArena {
    let mut arena = authored_fixture(count, links);
    let view = arena.root();
    if extract_only {
        let mut guard = work();
        let trees = Preprocessing {
            arena: &mut arena,
            view,
            work: &mut guard,
        }
        .extract_trees()
        .unwrap();
        arena.replace_trees(view, trees);
    } else {
        preprocess_trees(&mut arena, view, Cancellation::None).unwrap();
    }
    arena
}

fn authored_fixture(count: usize, links: &[Link<'_>]) -> GraphArena {
    let ids: Vec<_> = (1..=count).collect();
    let nodes: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(slot, &id)| {
            json!({
                "id": id, "parent": null,
                "topLeft": {"x": slot * 200, "y": (slot % 3) * 50},
                "width": 10.0, "height": 10.0, "fixed": false,
                "table": false, "isContainer": false, "forceHierarchy": false,
                "nears": [], "active": true, "ownsGraph": true,
            })
        })
        .collect();
    let edges: Vec<_> = links
        .iter()
        .enumerate()
        .map(|(index, &(from, to, arrows))| {
            json!({"id": 100 + index, "from": from + 1, "to": to + 1, "arrows": arrows})
        })
        .collect();
    let input = serde_json::from_value(json!({
        "nodes": nodes, "edges": edges,
        "containers": if ids.is_empty() { json!([]) } else { json!([[null, ids]]) },
        "sequences": [], "rootHierarchy": false, "extractOnly": false,
    }))
    .unwrap();
    source_fixture(&input).unwrap()
}

fn work() -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "PlaceTrees", MAX_PLACE_TREES_WORK_UNITS).unwrap()
}

fn run(
    count: usize,
    links: &[Link<'_>],
    extract_only: bool,
    ordered: bool,
) -> (i64, Vec<Vec<i64>>) {
    let mut arena = fixture(count, links, extract_only);
    let view = arena.root();
    let mut work = work();
    let mut stage = Preprocessing {
        arena: &mut arena,
        view,
        work: &mut work,
    };
    let placements = if ordered {
        stage.ordered_placement_trees()
    } else {
        stage.build_placement_trees()
    }
    .unwrap();
    let rows = placements
        .into_iter()
        .map(|id| {
            let tree = &arena.tree_records[id.0];
            std::iter::once(tree.node)
                .chain(tree.children.iter().map(|child| {
                    let child = &arena.tree_records[child.0];
                    assert_eq!(child.parent, Some(id));
                    let edge = &arena.ordered_graph.edges[child.sentinel_edge.unwrap()];
                    assert!(edge.from == tree.node || edge.to == tree.node);
                    assert!(edge.from == child.node || edge.to == child.node);
                    child.node
                }))
                .map(|slot| arena.ordered_graph.nodes[slot].id)
                .collect()
        })
        .collect();
    (work.used(), rows)
}

#[test]
fn arena_builds_and_orders_isolated_placement_trees() {
    assert_eq!(
        run(13, &MIXED, true, false),
        (25, vec![vec![1, 2], vec![1, 5], vec![1, 8, 9]])
    );
    assert_eq!(
        run(13, &MIXED, true, true),
        (58, vec![vec![1, 8, 9], vec![1, 2], vec![1, 5]])
    );
}

#[test]
fn arena_keeps_disconnected_placement_sentinels_separate() {
    assert_eq!(
        run(8, &DISCONNECTED, false, false),
        (17, vec![vec![1, 2, 3, 4], vec![6, 5]])
    );
    assert_eq!(
        run(8, &DISCONNECTED, false, true),
        (33, vec![vec![1, 2, 3, 4], vec![6, 5]])
    );
}

#[test]
fn arena_retains_direction_order_across_independent_graphs() {
    for _ in 0..40 {
        assert_eq!(
            run(7, &DIRECTIONS, true, false),
            (19, vec![vec![1, 2, 3, 4], vec![1, 5, 6, 7]])
        );
    }
    assert_eq!(
        run(7, &DIRECTIONS, true, true),
        (35, vec![vec![1, 2, 3, 4], vec![1, 5, 6, 7]])
    );
    let mut names = ["Bidirectional", "Inwards", "Outwards", "Other"];
    names.sort_unstable_by_key(|name| direction_order(name));
    assert_eq!(names, ["Outwards", "Inwards", "Bidirectional", "Other"]);
}

#[test]
fn arena_distinguishes_raw_arrowheads_and_attached_roots() {
    let links = [
        (1, 0, TRIANGLE),
        (2, 0, ["", "diamond"]),
        (3, 0, ["", "diamond"]),
        (4, 0, ["triangle", "triangle"]),
        (0, 5, TRIANGLE),
        (0, 6, TRIANGLE),
        (0, 7, UNDIRECTED),
        (0, 8, UNDIRECTED),
    ];
    assert_eq!(
        run(9, &links, true, false),
        (
            27,
            vec![vec![1, 2], vec![1, 3, 4], vec![1, 6, 7, 8, 9], vec![1, 5]]
        )
    );
    assert_eq!(
        run(9, &links, true, true),
        (
            55,
            vec![vec![1, 6, 7, 8, 9], vec![1, 3, 4], vec![1, 2], vec![1, 5]]
        )
    );
    assert_eq!(
        run(9, &ATTACHED, false, false),
        (11, vec![vec![1, 4], vec![2, 7]])
    );
    assert_eq!(
        run(9, &ATTACHED, false, true),
        (27, vec![vec![1, 4], vec![2, 7]])
    );
}

#[test]
fn arena_reconnects_the_first_selected_tree_in_source_node_and_edge_order() {
    for (case, count, links, extract_only, units, nodes, edges) in [
        (
            "isolated",
            13,
            &MIXED[..],
            true,
            38,
            &[1, 8, 12, 13, 9, 10, 11][..],
            &[[1, 8], [8, 12], [8, 13], [1, 9], [9, 10], [9, 11]][..],
        ),
        (
            "attached",
            9,
            &ATTACHED[..],
            false,
            20,
            &[1, 2, 3, 4, 5, 6][..],
            &[[1, 2], [2, 3], [3, 1], [1, 4], [4, 5], [4, 6]][..],
        ),
    ] {
        let mut arena = fixture(count, links, extract_only);
        let view = arena.root();
        let mut guard = work();
        let mut phase = Preprocessing {
            arena: &mut arena,
            view,
            work: &mut guard,
        };
        let trees = phase.ordered_placement_trees().unwrap();
        let before = phase.work.used();
        let placed = phase.initialize_placement_tree(trees[0], None);
        placed.unwrap();
        let added_units = guard.used() - before;
        let id = |slot: usize| arena.ordered_graph.nodes[slot].id;
        let graph = arena.view(view);
        assert_eq!(added_units, units, "{case}");
        assert_eq!(
            graph.nodes.iter().copied().map(id).collect::<Vec<_>>(),
            nodes,
            "{case}"
        );
        assert_eq!(
            graph
                .edges
                .iter()
                .map(|&slot| {
                    let edge = &arena.ordered_graph.edges[slot];
                    [id(edge.from), id(edge.to)]
                })
                .collect::<Vec<_>>(),
            edges,
            "{case}"
        );
        for &node in &graph.nodes[if extract_only { 1 } else { 3 }..] {
            assert_eq!(arena.node_state[node].graph, Some(view));
            assert_eq!(
                arena.node_state[node].top_left,
                Some(Point { x: 0.0, y: 0.0 })
            );
        }
    }
}

#[test]
fn place_without_tree_sentinels_matches_source_budget_and_container_probe() {
    for (count, limit) in [(0, 1), (1, 14), (2, 25), (8, 91)] {
        let mut arena = fixture(count, &[], false);
        let view = arena.root();
        let mut run = |container, limit| {
            place_trees_with_work_limit(
                &mut arena,
                view,
                container,
                Cancellation::None,
                limit,
                |_, _, _, _| panic!("tree-free view reached geometry"),
            )
        };
        assert!(matches!(run(None, limit - 1), Err(Error::WorkLimit)));
        assert_eq!(
            run(None, MAX_PLACE_TREES_WORK_UNITS).unwrap(),
            limit,
            "bodies={count}"
        );
        assert_eq!(run(None, limit).unwrap(), limit, "bodies={count}");
        if count != 0 {
            assert_eq!(run(Some(0), limit).unwrap(), limit);
        }
        assert!(matches!(run(Some(count), limit), Err(Error::InvalidGraph)));
    }
}

#[test]
fn failed_placement_after_reconnect_keeps_original_forest_and_order() {
    let mut arena = fixture(9, &ATTACHED, false);
    let view = arena.root();
    let before = super::super::proof::capture(&arena, view, 0);
    let points = |arena: &GraphArena| {
        arena
            .node_state
            .iter()
            .map(|node| node.top_left)
            .collect::<Vec<_>>()
    };
    let old_positions = points(&arena);
    let old_tree_count = arena.tree_records.len();
    let mut reached = false;
    let result = place_trees_with_work_limit(
        &mut arena,
        view,
        None,
        Cancellation::None,
        MAX_PLACE_TREES_WORK_UNITS,
        |state, root, _, prior| {
            assert_eq!(state.arena.view(view).nodes, [0, 1, 2, 3, 4, 5]);
            assert_eq!(state.tree(root).node, 0);
            assert!(prior.is_empty());
            reached = true;
            Err(Error::InvalidGraph)
        },
    );
    assert!(reached);
    assert!(matches!(result, Err(Error::InvalidGraph)));
    assert_eq!(super::super::proof::capture(&arena, view, 0), before);
    assert_eq!(points(&arena), old_positions);
    assert_eq!(arena.tree_records.len(), old_tree_count);
}

fn install_tree(arena: &mut GraphArena, parents: &[Option<(usize, usize)>]) {
    arena.tree_records = parents
        .iter()
        .enumerate()
        .map(|(node, parent)| TreeView {
            node,
            parent: parent.map(|(slot, _)| TreeId(slot)),
            children: Default::default(),
            sentinel_edge: parent.map(|(_, slot)| slot),
            orientation: None,
        })
        .collect();
    for (child, parent) in parents.iter().enumerate() {
        if let Some((root, _)) = parent {
            arena.tree_records[*root].children.push(TreeId(child));
        }
    }
}

fn put_bodies(arena: &mut GraphArena, bodies: &[[f64; 4]]) {
    for (slot, &[x, y, width, height]) in bodies.iter().enumerate() {
        arena.node_state[slot].top_left = Some(Point { x, y });
        arena.ordered_graph.nodes[slot].width = width;
        arena.ordered_graph.nodes[slot].height = height;
    }
}

fn bodies(arena: &GraphArena) -> Vec<[f64; 4]> {
    arena
        .ordered_graph
        .nodes
        .iter()
        .zip(&arena.node_state)
        .map(|(node, state)| {
            let Point { x, y } = state.top_left.unwrap();
            [x, y, node.width, node.height]
        })
        .collect()
}

const INITIAL_BODIES: [[f64; 4]; 5] = [
    [7.25, 11.5, 24.0, 33.0],
    [5.5, 90.25, 12.0, 16.0],
    [41.75, 117.5, 10.0, 17.0],
    [2.5, 180.25, 7.0, 9.0],
    [13.25, 20.5, 2.0, 4.0],
];

fn motion_case() -> GraphArena {
    let mut arena = authored_fixture(5, &[(1, 0, TRIANGLE), (0, 2, TRIANGLE), (1, 3, TRIANGLE)]);
    let view = arena.root();
    arena.view_mut(view).nodes.truncate(4);
    arena.containers_mut(view).insert(None, vec![0, 1, 2, 3]);
    arena.containers_mut(view).insert(Some(0), vec![4]);
    arena.node_state[0].is_container = true;
    arena.ordered_graph.nodes[4].parent = Some(0);
    install_tree(
        &mut arena,
        &[None, Some((0, 0)), Some((0, 1)), Some((1, 2))],
    );
    put_bodies(&mut arena, &INITIAL_BODIES);
    for (slot, edge) in arena.ordered_graph.edges.iter_mut().enumerate() {
        edge.label = Some(Label {
            text: "label".into(),
            width: 25.0,
            height: 12.0,
        });
        edge.min_height = 20.0;
        edge.min_width = 34.0;
        arena.edge_labels.insert(
            slot,
            EdgeLabelState {
                anchor: Some(Anchor::OutsideBottomCenter),
                percentage: 0.17,
                fixed: false,
            },
        );
    }
    arena
}

#[test]
fn source_tree_axes_motion_translates_live_owned_descendants_and_charges_each_visit() {
    let a = INITIAL_BODIES;
    for (direction, work_by_phase, inverted) in [
        (Direction::Bottom, [7, 7, 7, 12], a),
        (
            Direction::Top,
            [7, 21, 35, 40],
            [
                [-31.25, -44.5, 24.0, 33.0],
                [-17.5, -106.25, 12.0, 16.0],
                [-51.75, -134.5, 10.0, 17.0],
                [-9.5, -189.25, 7.0, 9.0],
                [-25.25, -35.5, 2.0, 4.0],
            ],
        ),
        (
            Direction::Left,
            [7, 35, 63, 68],
            [
                [-44.5, -31.25, 33.0, 24.0],
                [-106.25, -17.5, 16.0, 12.0],
                [-134.5, -51.75, 17.0, 10.0],
                [-189.25, -9.5, 9.0, 7.0],
                [-38.5, -22.25, 2.0, 4.0],
            ],
        ),
        (
            Direction::Right,
            [7, 21, 35, 40],
            [
                [11.5, 7.25, 33.0, 24.0],
                [90.25, 5.5, 16.0, 12.0],
                [117.5, 41.75, 17.0, 10.0],
                [180.25, 2.5, 9.0, 7.0],
                [17.5, 16.25, 2.0, 4.0],
            ],
        ),
    ] {
        let mut arena = motion_case();
        let view = arena.root();
        let mut guard = work();
        let mut stage = Preprocessing {
            arena: &mut arena,
            view,
            work: &mut guard,
        };
        let root = TreeId(0);
        stage.set_orientation(root, direction).unwrap();
        assert_eq!(stage.work.used(), work_by_phase[0]);
        assert!(
            stage
                .arena
                .tree_records
                .iter()
                .all(|tree| tree.orientation == Some(direction))
        );
        stage.invert_orientation_to_bottom(root, direction).unwrap();
        assert_eq!(bodies(stage.arena), inverted);
        assert_eq!(stage.work.used(), work_by_phase[1]);
        stage.invert_orientation_to_bottom(root, direction).unwrap();
        assert_eq!(bodies(stage.arena), INITIAL_BODIES);
        assert_eq!(stage.work.used(), work_by_phase[2]);
        stage
            .offset_subtree(TreeId(1), Point { x: -5.25, y: 30.75 })
            .unwrap();
        assert_eq!(
            bodies(stage.arena),
            [
                a[0],
                [0.25, 121.0, 12.0, 16.0],
                a[2],
                [-2.75, 211.0, 7.0, 9.0],
                a[4]
            ]
        );
        assert_eq!(stage.work.used(), work_by_phase[3]);
    }
}

#[test]
fn source_tree_caption_side_percentage_and_work_match_go_in_all_axes() {
    for (direction, label, [attached, isolated]) in [
        (Direction::Bottom, Anchor::UnlockedTop, [8, 17]),
        (Direction::Top, Anchor::UnlockedTop, [36, 45]),
        (Direction::Left, Anchor::UnlockedBottom, [64, 73]),
        (Direction::Right, Anchor::UnlockedBottom, [36, 45]),
    ] {
        for (is_isolated, expected_work) in [(false, attached), (true, isolated)] {
            let mut arena = motion_case();
            let view = arena.root();
            let mut guard = work();
            let mut stage = Preprocessing {
                arena: &mut arena,
                view,
                work: &mut guard,
            };
            let root = TreeId(0);
            stage.set_orientation(root, direction).unwrap();
            stage.invert_orientation_to_bottom(root, direction).unwrap();
            let before = bodies(stage.arena);
            let used = stage.work.used();
            stage.position_tree_edge_labels(root, is_isolated).unwrap();
            assert_eq!(bodies(stage.arena), before);
            assert_eq!(stage.work.used() - used, expected_work);
            let expected = if is_isolated {
                [
                    (label, -0.039_719_626_168_224_3),
                    (label, 0.885_572_139_303_482_6),
                ]
            } else {
                [(Anchor::OutsideBottomCenter, 0.17); 2]
            };
            for (slot, (anchor, percentage)) in expected.into_iter().enumerate() {
                let label = stage.arena.edge_labels[&slot];
                assert_eq!((label.anchor, label.percentage), (Some(anchor), percentage));
            }
            let label = stage.arena.edge_labels[&2];
            assert_eq!(
                (label.anchor, label.percentage),
                (Some(Anchor::UnlockedMiddle), 0.5)
            );
        }
    }
}

#[test]
fn source_tree_validates_bottom_geometry_before_mutating_any_caption() {
    let mut arena = authored_fixture(3, &[(1, 0, TRIANGLE), (2, 0, TRIANGLE)]);
    let view = arena.root();
    install_tree(&mut arena, &[None, Some((0, 0)), Some((0, 1))]);
    put_bodies(
        &mut arena,
        &[
            [0.0, 0.0, 10.0, 10.0],
            [0.0, 20.0, 10.0, 10.0],
            [20.0, 5.0, 10.0, 10.0],
        ],
    );
    arena.tree_records[0].orientation = Some(Direction::Bottom);
    arena.ordered_graph.edges[0].label = Some(Label {
        text: String::new(),
        width: 0.0,
        height: 0.0,
    });
    arena.ordered_graph.edges[0].min_height = 10.0;
    let mut guard = work();
    let mut stage = Preprocessing {
        arena: &mut arena,
        view,
        work: &mut guard,
    };
    assert!(matches!(
        stage.position_tree_edge_labels(TreeId(0), true),
        Err(Error::InvalidGraph)
    ));
    assert_eq!(
        stage.arena.edge_labels.get(&0).copied().unwrap_or_default(),
        EdgeLabelState::default()
    );
}

#[test]
fn source_tree_checks_bottom_spacing_and_restores_axes_on_caption_error() {
    let mut arena = authored_fixture(2, &[]);
    let view = arena.root();
    install_tree(&mut arena, &[None, Some((0, 0))]);
    put_bodies(
        &mut arena,
        &[[0.0, 0.0, 10.0, 10.0], [0.0, 20.0, 10.0, 10.0]],
    );
    let mut guard = work();
    let mut stage = Preprocessing {
        arena: &mut arena,
        view,
        work: &mut guard,
    };
    stage.validate_bottom_orientation(TreeId(0)).unwrap();
    stage.arena.node_state[1].top_left.as_mut().unwrap().y = 5.0;
    assert!(matches!(
        stage.validate_bottom_orientation(TreeId(0)),
        Err(Error::InvalidGraph)
    ));

    put_bodies(
        stage.arena,
        &[[10.0, 20.0, 10.0, 20.0], [10.0, 20.0, 6.0, 8.0]],
    );
    stage.arena.tree_records[0].orientation = Some(Direction::Right);
    let before = bodies(stage.arena);
    assert!(matches!(
        stage.position_tree_edge_labels(TreeId(0), true),
        Err(Error::InvalidGraph)
    ));
    assert_eq!(bodies(stage.arena), before);
}

fn construction_case(name: &str) -> GraphArena {
    use crate::layout_graph::source_views::EdgeEndpointLabels;

    if name == "uneven-contours" {
        return uneven_contour_case();
    }
    let mut arena = motion_case();
    let view = arena.root();
    if name == "bare" {
        return arena;
    }
    if name == "decorated" {
        for (slot, size, position, icon) in [
            (0, Some([60.0, 13.0]), Some(11), None),
            (1, None, None, Some(5)),
            (2, Some([75.0, 40.0]), Some(7), None),
            (3, Some([25.0, 20.0]), Some(3), Some(12)),
        ] {
            arena.ordered_graph.nodes[slot].label = size.map(|[width, height]| Label {
                text: String::from("caption"),
                width,
                height,
            });
            arena.set_decoration_positions(slot, position, icon);
        }
        return arena;
    }

    arena.tree_records[1].children.clear();
    for node in &mut arena.ordered_graph.nodes[1..3] {
        node.width = 39.0;
        node.height = 28.0;
    }
    arena.ordered_graph.edges[0].source_arrow = true;
    arena.ordered_graph.edges[0].target_arrow = false;
    arena.ordered_graph.edges[0].reversed_for_layout = true;
    arena
        .edge_arrowheads
        .insert(0, ["triangle".into(), String::new()]);
    for (edge, (min, size)) in [
        (137.0, [Some([122.0, 18.0]), None]),
        (134.0, [None, Some([119.0, 18.0])]),
    ]
    .into_iter()
    .enumerate()
    {
        arena.ordered_graph.edges[edge].label = None;
        arena.ordered_graph.edges[edge].min_width = min;
        arena.ordered_graph.edges[edge].min_height = min;
        arena.edge_endpoint_labels.insert(
            edge,
            EdgeEndpointLabels {
                size,
                text_bytes: [0; 2],
                stroke_width: None,
            },
        );
    }
    if name == "explicit-stroke" || name == "horizontal-flow" {
        arena.edge_endpoint_labels.get_mut(&0).unwrap().stroke_width = Some(2);
    }
    if name == "horizontal-flow" {
        arena.directions_mut(view).insert(None, Direction::Right);
    }
    if name == "override-and-nil-authored" {
        arena.ordered_graph.edges[0].min_height = 181.0;
        arena.ordered_graph.edges[1].absolute_id.clear();
    }
    arena
}

fn uneven_contour_case() -> GraphArena {
    let parents = [0, 0, 1, 1, 1, 2, 2, 3, 3, 3, 4];
    let links: Vec<_> = parents
        .iter()
        .enumerate()
        .map(|(edge, &parent)| (parent, edge + 1, UNDIRECTED))
        .collect();
    let mut arena = authored_fixture(12, &links);
    let tree: Vec<_> = std::iter::once(None)
        .chain(
            parents
                .into_iter()
                .enumerate()
                .map(|(edge, parent)| Some((parent, edge))),
        )
        .collect();
    install_tree(&mut arena, &tree);
    let bodies = std::array::from_fn::<_, 12, _>(|index| {
        let index = u32::try_from(index).unwrap();
        [
            f64::from(31 * index) + 0.25,
            f64::from(index % 3) * 3.25,
            f64::from(10 + 5 * (index % 5)),
            f64::from(14 + 3 * (index % 4)),
        ]
    });
    put_bodies(&mut arena, &bodies);
    for (slot, width, height, position) in [(10, 166.0, 40.0, 7), (8, 74.0, 25.0, 11)] {
        arena.ordered_graph.nodes[slot].label = Some(Label {
            text: String::from("caption"),
            width,
            height,
        });
        arena.set_decoration_positions(slot, Some(position), None);
    }
    arena.set_decoration_positions(7, None, Some(3));
    arena
}

#[test]
fn source_tree_constructs_each_rank_and_contour_at_the_pinned_work_boundary() {
    type Scenario = (String, Direction, i64, Vec<[f64; 4]>);
    let scenarios: Vec<Scenario> =
        serde_json::from_str(include_str!("../testdata/construction.json")).unwrap();
    assert_eq!(scenarios.len(), 28);
    for (name, direction, expected_work, expected_bodies) in scenarios {
        let mut arena = construction_case(&name);
        let view = arena.root();
        let mut guard = work();
        guard.set_limit(expected_work);
        let mut stage = Preprocessing {
            arena: &mut arena,
            view,
            work: &mut guard,
        };
        stage
            .construct_to_orientation(TreeId(0), direction)
            .unwrap_or_else(|error| {
                panic!("{name} {direction:?}: {error} (used {})", stage.work.used());
            });
        assert_eq!(bodies(stage.arena), expected_bodies, "{name} {direction:?}");
        assert_eq!(stage.work.used(), expected_work, "{name} {direction:?}");
    }
}

fn trial_case(fixed: bool) -> GraphArena {
    use crate::layout_graph::source_views::NodeState;

    let mut arena = motion_case();
    let view = arena.root();
    for [x, y, width, height] in [
        [180.0, 280.0, 33.0, 41.0],
        [20.0, 225.0, 16.0, 55.0],
        [-200.0, -300.0, 27.0, 40.0],
        [-20.0, -180.0, 15.0, 40.0],
    ] {
        let slot = arena.ordered_graph.nodes.len();
        let mut node = arena.ordered_graph.nodes[0].clone();
        node.id = i64::try_from(slot + 1).unwrap();
        node.input_index = slot;
        node.absolute_id = node.id.to_string();
        node.incident_edges.clear();
        node.width = width;
        node.height = height;
        arena.ordered_graph.nodes.push(node);
        arena.node_state.push(NodeState {
            graph: Some(view),
            top_left: Some(Point { x, y }),
            ..NodeState::default()
        });
        arena.view_mut(view).nodes.push(slot);
        arena
            .containers_mut(view)
            .get_mut(&None)
            .unwrap()
            .push(slot);
    }
    if fixed {
        arena.ordered_graph.nodes[5].fixed_top_left = Some(Point { x: 150.0, y: 260.0 });
    }
    let mut route = arena.ordered_graph.edges[0].clone();
    route.id = 200;
    route.label = None;
    route.from = 5;
    route.to = 6;
    arena.push_source_edge(route);
    arena.ordered_graph.nodes[5].incident_edges.push(3);
    arena.ordered_graph.nodes[6].incident_edges.push(3);
    arena.view_mut(view).edges.push(3);
    arena.edge_routes.insert(
        3,
        vec![
            Point { x: 180.0, y: 280.0 },
            Point { x: 540.0, y: 290.0 },
            Point { x: 20.0, y: 225.0 },
        ],
    );
    arena
}

#[test]
fn source_tree_trial_border_and_aspect_match_before_the_first_transaction() {
    type Scenario = (
        bool,
        Direction,
        i64,
        f64,
        f64,
        Option<f64>,
        Vec<f64>,
        Vec<[f64; 4]>,
        i64,
        u64,
    );
    let cases: Vec<Scenario> =
        serde_json::from_str(include_str!("../testdata/trial_positions.json")).unwrap();
    assert_eq!(cases.len(), 8);
    for (
        fixed,
        orientation,
        work_before,
        root,
        border,
        distance,
        obstacles,
        rows,
        ratio_work,
        bits,
    ) in cases
    {
        let mut arena = trial_case(fixed);
        let view = arena.root();
        let mut guard = work();
        let mut stage = Preprocessing {
            arena: &mut arena,
            view,
            work: &mut guard,
        };
        let tree = TreeId(0);
        stage.construct_to_orientation(tree, orientation).unwrap();
        let start = stage.work.used();
        let trial = stage.prepare_trial_positions(tree, orientation).unwrap();
        assert_eq!(
            (trial.root, trial.border, trial.distance),
            (root, border, distance.unwrap_or(f64::INFINITY))
        );
        assert_eq!(trial.obstacles, obstacles);
        assert_eq!(stage.work.used() - start, work_before);
        assert_eq!(bodies(stage.arena), rows, "fixed={fixed}, {orientation:?}");
        let before_ratio = stage.work.used();
        assert_eq!(
            stage.normalized_aspect_ratio().unwrap().to_bits(),
            bits,
            "fixed={fixed}, {orientation:?}"
        );
        assert_eq!(stage.work.used() - before_ratio, ratio_work);
    }
}
