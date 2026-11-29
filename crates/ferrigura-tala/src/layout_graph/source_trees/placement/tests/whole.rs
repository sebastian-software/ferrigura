// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/layout.go (Place).

use super::*;

const OUTWARD: [Link<'_>; 6] = [
    (0, 1, TRIANGLE),
    (0, 2, TRIANGLE),
    (0, 3, TRIANGLE),
    (0, 4, TRIANGLE),
    (0, 5, TRIANGLE),
    (0, 6, TRIANGLE),
];
const INWARD: [Link<'_>; 6] = [
    (1, 0, TRIANGLE),
    (2, 0, TRIANGLE),
    (3, 0, TRIANGLE),
    (4, 0, TRIANGLE),
    (5, 0, TRIANGLE),
    (6, 0, TRIANGLE),
];

fn prepared_case(name: &str) -> GraphArena {
    let (count, links, direction, fixed) = match name {
        "fixed-incoming" => (7, &INWARD[..], Some(Direction::Bottom), Some(100.0)),
        "fixed-incoming-unconstrained" => (7, &INWARD[..], Some(Direction::Bottom), Some(1_000.0)),
        "isolated-outward" => (7, &OUTWARD[..], Some(Direction::Right), None),
        "same-sentinel-both-directions" => (7, &DIRECTIONS[..], None, None),
        "attached-cycle" | "decorated-attached-cycle" => {
            (9, &ATTACHED[..], Some(Direction::Top), None)
        }
        _ => panic!("unknown whole-tree fixture {name}"),
    };
    let mut arena = authored_fixture(count, links);
    let view = arena.root();
    let bodies = (0..u32::try_from(count).unwrap())
        .map(|index| {
            [
                f64::from(230 * index) + 0.25,
                f64::from((index % 3) * 130),
                f64::from(18 + 3 * (index % 4)),
                f64::from(23 + 5 * (index % 3)),
            ]
        })
        .collect::<Vec<_>>();
    put_bodies(&mut arena, &bodies);
    if let Some(bound) = fixed {
        arena.ordered_graph.nodes[0].fixed_top_left = Some(Point { x: bound, y: bound });
    }
    if let Some(direction) = direction {
        arena.directions_mut(view).insert(None, direction);
    }
    for edge in arena.ordered_graph.edges.iter_mut().step_by(2) {
        edge.label = Some(Label {
            text: "connector".into(),
            width: 31.0,
            height: 13.0,
        });
        edge.min_width = 41.0;
        edge.min_height = 23.0;
    }
    if name == "decorated-attached-cycle" {
        arena.ordered_graph.nodes[4].label = Some(Label {
            text: "Caption".into(),
            width: 49.0,
            height: 19.0,
        });
        arena.ordered_graph.nodes[4]
            .packing_decoration
            .label_position_fixed = true;
        arena.set_decoration_positions(4, Some(1), None);
        arena.node_state[4].margin = [0.0, 29.0, 0.0, 0.0];
        arena.ordered_graph.nodes[5]
            .packing_decoration
            .icon_position_fixed = true;
        arena.set_decoration_positions(5, None, Some(7));
        arena.node_state[5].margin = [0.0, 0.0, 74.0, 0.0];
        arena.node_state[1].loop_offsets = Some([0.0, 25.0, 20.0, 0.0]);
    }
    preprocess_trees(&mut arena, view, Cancellation::None).unwrap();
    arena.compute_cell_size(view);
    arena
}

#[test]
fn source_tree_placement_matches_stock_go_geometry_orientation_and_work() {
    type Row = (f64, f64, f64, f64, Option<Direction>);
    type LabelReceipt = (i64, u8, String);
    type Case = (String, i64, Vec<i64>, Vec<i64>, Vec<Row>, Vec<LabelReceipt>);
    let cases: Vec<Case> = serde_json::from_str(include_str!("../../testdata/place.json")).unwrap();
    assert_eq!(cases.len(), 6);
    for (name, expected_work, expected_nodes, expected_edges, expected_rows, expected_labels) in
        cases
    {
        for limit in [MAX_PLACE_TREES_WORK_UNITS, expected_work] {
            let mut arena = prepared_case(&name);
            let view = arena.root();
            let tree_count = arena.tree_records.len();
            let used = arena
                .place_source_trees_with_work_limit(view, None, Cancellation::None, limit)
                .unwrap_or_else(|error| panic!("{name} at {limit}: {error}"));
            let actual_nodes: Vec<_> = arena
                .view(view)
                .nodes
                .iter()
                .map(|&slot| arena.ordered_graph.nodes[slot].id)
                .collect();
            let actual_edges: Vec<_> = arena
                .view(view)
                .edges
                .iter()
                .map(|&slot| arena.ordered_graph.edges[slot].id)
                .collect();
            let index = arena.node_to_tree(view).unwrap();
            let actual_rows: Vec<_> = bodies(&arena)
                .into_iter()
                .enumerate()
                .map(|(slot, [x, y, width, height])| {
                    let heading = index
                        .get(&slot)
                        .and_then(|id| arena.tree_records[id.0].orientation);
                    (x, y, width, height, heading)
                })
                .collect();
            let actual_labels: Vec<_> = arena
                .view(view)
                .edges
                .iter()
                .filter_map(|&slot| {
                    let edge = &arena.ordered_graph.edges[slot];
                    edge.label.as_ref()?;
                    let label = arena.edge_labels.get(&slot).copied().unwrap_or_default();
                    let code = match label.anchor {
                        None => 0,
                        Some(Anchor::UnlockedTop) => 34,
                        Some(Anchor::UnlockedMiddle) => 35,
                        Some(Anchor::UnlockedBottom) => 36,
                        unexpected => panic!("{name} unexpected anchor {unexpected:?}"),
                    };
                    Some((edge.id, code, label.percentage.to_bits().to_string()))
                })
                .collect();
            assert_eq!(actual_nodes, expected_nodes, "{name} node order");
            assert_eq!(actual_edges, expected_edges, "{name} edge order");
            let bit_rows = |rows: &[Row]| {
                rows.iter()
                    .map(|&(x, y, width, height, side)| {
                        ([x, y, width, height].map(f64::to_bits), side)
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                bit_rows(&actual_rows),
                bit_rows(&expected_rows),
                "{name} geometry and tree orientation"
            );
            assert_eq!(actual_labels, expected_labels, "{name} connector captions");
            assert_eq!(
                arena.tree_records.len(),
                tree_count,
                "{name} temporary records"
            );
            assert_eq!(used, expected_work, "{name} work");
        }

        let mut arena = prepared_case(&name);
        let view = arena.root();
        let before = super::super::super::proof::capture(&arena, view, 0);
        let before_bodies = bodies(&arena);
        let before_labels = arena.edge_labels.clone();
        assert!(
            matches!(
                arena.place_source_trees_with_work_limit(
                    view,
                    None,
                    Cancellation::None,
                    expected_work - 1
                ),
                Err(Error::WorkLimit)
            ),
            "{name} admitted less than the Go work boundary"
        );
        assert_eq!(super::super::super::proof::capture(&arena, view, 0), before);
        assert_eq!(bodies(&arena), before_bodies);
        assert_eq!(arena.edge_labels, before_labels);
    }
}

#[test]
fn source_mixed_tree_layout_recreates_the_original_positions_and_directions() {
    const BOTH: [&str; 2] = ["triangle", "triangle"];
    let input = [
        (0, 1, BOTH),
        (1, 2, BOTH),
        (2, 3, BOTH),
        (0, 4, BOTH),
        (4, 5, BOTH),
        (5, 4, BOTH),
        (6, 4, TRIANGLE),
        (4, 7, TRIANGLE),
        (5, 9, UNDIRECTED),
        (9, 10, UNDIRECTED),
        (7, 8, TRIANGLE),
        (11, 6, TRIANGLE),
        (12, 6, TRIANGLE),
        (7, 13, TRIANGLE),
        (10, 14, UNDIRECTED),
        (10, 15, UNDIRECTED),
    ];
    let mut arena = authored_fixture(16, &input);
    let view = arena.root();
    let points = [
        [300.0, 0.0],
        [500.0, 0.0],
        [700.0, 0.0],
        [900.0, 0.0],
        [300.0, 200.0],
        [800.0, 200.0],
        [200.0, 400.0],
        [400.0, 400.0],
        [600.0, 400.0],
        [800.0, 400.0],
        [1000.0, 400.0],
        [0.0, 600.0],
        [200.0, 600.0],
        [400.0, 600.0],
        [900.0, 600.0],
        [1100.0, 600.0],
    ];
    for (slot, (node, [x, y])) in arena.ordered_graph.nodes.iter_mut().zip(points).enumerate() {
        node.id = i64::try_from(slot).unwrap();
        node.width = 100.0;
        node.height = 100.0;
        arena.node_state[slot].top_left = Some(Point { x, y });
    }
    for edge in &mut arena.ordered_graph.edges {
        edge.id = 0;
    }
    assert_eq!(arena.view(view).nodes.len(), 16);
    assert_eq!(arena.view(view).edges.len(), 16);
    let mut work = work();
    let mut stage = Preprocessing {
        arena: &mut arena,
        view,
        work: &mut work,
    };
    let trees = stage.extract_trees().unwrap();
    arena.replace_trees(view, trees);
    arena
        .place_source_trees(view, None, Cancellation::None)
        .unwrap();

    let bodies = bodies(&arena);
    let relative = |node: usize, other: usize| {
        let [x, y, width, height] = bodies[node];
        let [ox, oy, ow, oh] = bodies[other];
        match (x + width < ox, ox + ow < x, y + height < oy, oy + oh < y) {
            (true, false, false, false) => Some(Direction::Left),
            (false, true, false, false) => Some(Direction::Right),
            (false, false, true, false) => Some(Direction::Top),
            (false, false, false, true) => Some(Direction::Bottom),
            _ => None,
        }
    };
    for (node, other, expected) in [
        (4, 5, Direction::Left),
        (4, 0, Direction::Top),
        (0, 1, Direction::Top),
        (1, 2, Direction::Top),
        (2, 3, Direction::Top),
        (4, 6, Direction::Bottom),
        (6, 12, Direction::Bottom),
        (6, 11, Direction::Bottom),
        (4, 7, Direction::Right),
        (7, 8, Direction::Right),
        (7, 13, Direction::Right),
        (5, 9, Direction::Left),
        (9, 10, Direction::Left),
        (10, 14, Direction::Left),
        (10, 15, Direction::Left),
    ] {
        assert_eq!(relative(node, other), Some(expected), "{node} to {other}");
    }
    let positions: Vec<_> = bodies.into_iter().map(|[x, y, _, _]| [x, y]).collect();
    assert_eq!(
        positions,
        [
            [300.0, 400.0],
            [300.0, 600.0],
            [300.0, 800.0],
            [300.0, 1000.0],
            [300.0, 200.0],
            [800.0, 200.0],
            [300.0, 0.0],
            [100.0, 200.0],
            [-100.0, 275.0],
            [1000.0, 200.0],
            [1200.0, 200.0],
            [375.0, -200.0],
            [225.0, -200.0],
            [-100.0, 125.0],
            [1400.0, 125.0],
            [1400.0, 275.0],
        ]
    );
}

pub(super) fn original_branching_fixture(tree_count: usize) -> GraphArena {
    let count = 3 + tree_count * 3;
    let links: Vec<_> = [(0, 1), (1, 2), (2, 0)]
        .into_iter()
        .chain(
            (3..count)
                .step_by(3)
                .flat_map(|root| [(0, root), (root, root + 1), (root, root + 2)]),
        )
        .map(|(from, to)| (from, to, UNDIRECTED))
        .collect();
    let mut arena = authored_fixture(count, &links);
    let view = arena.root();
    for (slot, node) in arena.ordered_graph.nodes.iter_mut().enumerate() {
        let id = if slot < 3 { slot + 1 } else { 1_000 + slot - 3 };
        node.id = i64::try_from(id).unwrap();
        arena.node_state[slot].top_left = Some(Point {
            x: f64::from(u32::try_from(id * 20).unwrap()),
            y: 0.0,
        });
    }
    for (slot, edge) in arena.ordered_graph.edges.iter_mut().enumerate() {
        edge.id = 0;
        let mut route = Vec::with_capacity(4);
        route.extend([
            arena.node_state[edge.from].top_left.unwrap(),
            arena.node_state[edge.to].top_left.unwrap(),
        ]);
        arena.edge_routes.insert(slot, route);
    }
    preprocess_trees(&mut arena, view, Cancellation::None).unwrap();
    assert_eq!(arena.view(view).nodes, [0, 1, 2]);
    assert_eq!(arena.trees(view)[&Some(0)].len(), tree_count);
    arena
}

#[test]
fn source_tree_stage_accepts_the_original_four_branch_exact_budget() {
    let mut arena = original_branching_fixture(4);
    let view = arena.root();
    let exact_work = 16_407;
    let used = arena
        .place_source_trees_with_work_limit(view, None, Cancellation::None, exact_work)
        .unwrap();
    assert_eq!(used, exact_work);
}

pub(super) fn tree_snapshot(arena: &GraphArena) -> Vec<u8> {
    GraphArena::marshal_source_graph(Some((arena, arena.root())), Some(Cancellation::None)).unwrap()
}

pub(super) fn route_storage(arena: &GraphArena) -> Vec<Option<(*const Point, usize)>> {
    (0..arena.ordered_graph.edges.len())
        .map(|edge| {
            arena
                .edge_routes
                .get(&edge)
                .map(|route| (route.as_ptr(), route.capacity()))
        })
        .collect()
}

#[test]
fn source_tree_placement_rejects_one_unit_below_the_original_exact_budget() {
    let mut arena = original_branching_fixture(4);
    let view = arena.root();
    let before = tree_snapshot(&arena);
    let storage = route_storage(&arena);
    let outcome = arena.place_source_trees_with_work_limit(view, None, Cancellation::None, 16_406);
    assert_eq!(outcome, Err(Error::WorkLimit));
    assert_eq!(tree_snapshot(&arena), before);
    assert_eq!(route_storage(&arena), storage);
}

fn verify_branch_budget_rollback(tree_count: usize, limit: i64) {
    let mut arena = original_branching_fixture(tree_count);
    let view = arena.root();
    let first_leaf = 4;
    let original_tree = arena.node_to_tree(view).unwrap()[&first_leaf];
    let original_orientation = arena.tree_records[original_tree.0].orientation;
    let before = tree_snapshot(&arena);
    let storage = route_storage(&arena);
    let mut reconnected = false;
    let mut positioned = false;
    let outcome = place_trees_with_work_limit(
        &mut arena,
        view,
        None,
        Cancellation::None,
        limit,
        |state, tree, container, previous| {
            reconnected |= state.arena.view(view).nodes.contains(&first_leaf);
            let result = state.place_tree(tree, container, previous, Cancellation::None);
            positioned |= reconnected
                && state.arena.tree_records[original_tree.0].orientation != original_orientation
                && state.arena.node_state[first_leaf]
                    .top_left
                    .is_some_and(|position| position.y > 0.0);
            result
        },
    );
    assert_eq!(outcome, Err(Error::WorkLimit));
    assert!(reconnected && positioned);
    assert_eq!(tree_snapshot(&arena), before);
    assert_eq!(route_storage(&arena), storage);
}

#[test]
fn source_tree_placement_aggregate_budget_rolls_back_an_earlier_placed_tree() {
    verify_branch_budget_rollback(12, 5_000);
}

#[test]
fn source_tree_placement_hostile_budget_restores_all_earlier_trees() {
    verify_branch_budget_rollback(32, 1_000_000);
}

#[test]
fn source_tree_placement_restores_earlier_reconnections_when_a_late_edge_is_missing() {
    let mut arena = original_branching_fixture(12);
    let view = arena.root();
    let late_root = *arena.trees(view)[&Some(0)].last().unwrap();
    let children = &arena.tree_records[late_root.0].children;
    assert!(children.len() >= 2);
    let child = *children.last().unwrap();
    let before = tree_snapshot(&arena);
    let sentinel = arena.tree_records[child.0].sentinel_edge.take().unwrap();
    let storage = route_storage(&arena);
    let mut reconnected = false;
    let outcome = place_trees_with_work_limit(
        &mut arena,
        view,
        None,
        Cancellation::None,
        MAX_PLACE_TREES_WORK_UNITS,
        |state, tree, container, previous| {
            reconnected |= state.arena.view(view).nodes.contains(&4);
            state.place_tree(tree, container, previous, Cancellation::None)
        },
    );
    assert_eq!(outcome, Err(Error::InvalidGraph));
    assert!(reconnected);
    assert!(arena.tree_records[child.0].sentinel_edge.is_none());
    arena.tree_records[child.0].sentinel_edge = Some(sentinel);
    assert_eq!(tree_snapshot(&arena), before);
    assert_eq!(route_storage(&arena), storage);
}
