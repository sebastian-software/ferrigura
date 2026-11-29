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
        arena.node_state[4].margin = [29.0, 0.0, 0.0, 0.0];
        arena.ordered_graph.nodes[5]
            .packing_decoration
            .icon_position_fixed = true;
        arena.set_decoration_positions(5, None, Some(7));
        arena.node_state[5].margin = [0.0, 74.0, 0.0, 0.0];
        arena.node_state[1].loop_offsets = Some([0.0, 25.0, 20.0, 0.0]);
    }
    preprocess_trees(&mut arena, view, Cancellation::None).unwrap();
    arena.compute_cell_size(view);
    arena
}

#[test]
fn source_tree_placement_matches_stock_go_geometry_orientation_and_work() {
    type Row = (f64, f64, f64, f64, Option<Direction>);
    type LabelReceipt = (i64, u8, u64);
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
                    Some((edge.id, code, label.percentage.to_bits()))
                })
                .collect();
            assert_eq!(actual_nodes, expected_nodes, "{name} node order");
            assert_eq!(actual_edges, expected_edges, "{name} edge order");
            assert_eq!(
                actual_rows, expected_rows,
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
