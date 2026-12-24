// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{swap,swap_neighbourhood_test}.go.

use super::super::{HierarchyId, TreeId, tests::arena};
use super::*;
use crate::fast_hash::FastHashMap;
use crate::go_rand::fixture_legacy::LegacyRand;

#[test]
fn source_nearest_swaps_match_the_original_stable_sort() {
    let mut random = LegacyRand::new(11);
    let mut out = Vec::new();
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    let mut retain = |value: u64| {
        digest = (digest ^ value).wrapping_mul(0x0100_0000_01b3);
    };
    for trial in 0..3000 {
        let count = 1 + usize::try_from(random.intn(14)).unwrap();
        let mut graph = arena(count + 1, &[]);
        let view = graph.root();
        let mut trees = FastHashMap::default();
        let siblings: Vec<_> = (0..count).collect();
        for &slot in &siblings {
            let body = &mut graph.ordered_graph.nodes[slot];
            body.width = f64::from(u32::try_from(10 * (1 + random.intn(3))).unwrap());
            body.height = f64::from(u32::try_from(10 * (1 + random.intn(3))).unwrap());
            graph.node_state[slot].top_left = (random.intn(8) != 0).then(|| Point {
                x: f64::from(u32::try_from(10 * random.intn(6)).unwrap()),
                y: f64::from(u32::try_from(10 * random.intn(6)).unwrap()),
            });
            match random.intn(12) {
                0 => body.fixed_top_left = Some(Point { x: 0.0, y: 0.0 }),
                1 => graph.node_state[slot].hierarchy = Some(HierarchyId(0)),
                2 => {
                    trees.insert(slot, TreeId(0));
                }
                _ => {}
            }
        }
        graph.replace_node_to_tree(view, trees);
        let mut current = usize::try_from(random.intn(count as u64)).unwrap();
        if random.intn(10) == 0 {
            current = count;
            graph.node_state[count].top_left = Some(Point { x: 15.0, y: 25.0 });
            graph.ordered_graph.nodes[count].id = 99;
        }
        let limit = 1 + usize::try_from(random.intn(SWAP_NEIGHBORHOOD as u64)).unwrap();
        graph
            .nearest_swap_candidates(view, current, &siblings, limit, &mut out)
            .unwrap();

        let mut expected: Vec<_> =
            graph
                .node_box(current)
                .unwrap()
                .map_or_else(Vec::new, |origin| {
                    let origin = center(origin);
                    siblings
                        .iter()
                        .filter_map(|&slot| {
                            let node = &graph.ordered_graph.nodes[slot];
                            if slot == current
                                || graph.node_state[slot].hierarchy.is_some()
                                || node.fixed_top_left.is_some()
                                || graph.node_to_tree(view).unwrap().contains_key(&slot)
                            {
                                return None;
                            }
                            let point = center(graph.node_box(slot).unwrap()?);
                            let dx = point.x - origin.x;
                            let dy = point.y - origin.y;
                            Some((slot, dx * dx + dy * dy))
                        })
                        .collect()
                });
        expected.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
        expected.truncate(limit);
        expected.sort_unstable_by_key(|&(slot, _)| slot);
        assert_eq!(
            out,
            expected
                .into_iter()
                .map(|(slot, _)| slot)
                .collect::<Vec<_>>(),
            "trial {trial}"
        );
        retain(out.len() as u64);
        for &slot in &out {
            retain(u64::try_from(graph.ordered_graph.nodes[slot].id).unwrap());
        }
    }
    assert_eq!(digest, 0xa0a8_f851_f9c8_18d4);
}

#[test]
fn source_nearest_swaps_normalize_nan_and_bound_the_output() {
    let mut graph = arena(10, &[]);
    let view = graph.root();
    let positions = [
        0.0,
        f64::NAN,
        20.0,
        -20.0,
        f64::INFINITY,
        10.0,
        12.0,
        13.0,
        -13.0,
        14.0,
    ];
    for (state, x) in graph.node_state.iter_mut().zip(positions) {
        state.top_left = Some(Point { x, y: 0.0 });
    }
    let siblings: Vec<_> = (1..10).collect();
    let mut out = Vec::new();
    for (limit, expected) in [
        (0, &[][..]),
        (1, &[6][..]),
        (4, &[6, 7, 8, 9][..]),
        (6, &[3, 6, 7, 8, 9, 10][..]),
        (99, &[3, 6, 7, 8, 9, 10][..]),
    ] {
        graph
            .nearest_swap_candidates(view, 0, &siblings, limit, &mut out)
            .unwrap();
        assert_eq!(
            out.iter()
                .map(|&slot| graph.ordered_graph.nodes[slot].id)
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn source_swap_positions_match_go_for_all_axes_and_move_owned_children() {
    type Case = (String, f64, f64, bool, [[f64; 2]; 4]);
    let fixtures: Vec<Case> =
        serde_json::from_str(include_str!("testdata/positions.json")).unwrap();
    assert_eq!(fixtures.len(), 18);
    for (axis, x, y, aligned, expected) in fixtures {
        let mut graph = arena(4, &[]);
        let view = graph.root();
        for (slot, [x, y, width, height]) in [
            [-7.25, 13.5, 22.0, 31.0],
            [x, y, 13.0, 19.0],
            [-4.0, 19.5, 2.0, 2.0],
            [x + 3.5, y + 2.0, 2.0, 2.0],
        ]
        .into_iter()
        .enumerate()
        {
            graph.node_state[slot].top_left = Some(Point { x, y });
            graph.ordered_graph.nodes[slot].width = width;
            graph.ordered_graph.nodes[slot].height = height;
        }
        let containers = graph.containers_mut(view);
        containers.insert(None, vec![0, 1]);
        containers.insert(Some(0), vec![2]);
        containers.insert(Some(1), vec![3]);
        for parent in 0..2 {
            graph.node_state[parent].is_container = true;
            graph.ordered_graph.nodes[parent + 2].parent = Some(parent);
        }
        graph
            .swap_node_positions(
                0,
                1,
                if aligned {
                    SwapPositions::Aligned
                } else {
                    SwapPositions::Plain
                },
            )
            .unwrap();
        let actual: [[u64; 2]; 4] = std::array::from_fn(|slot| {
            let Point { x, y } = graph.node_state[slot].top_left.unwrap();
            [x.to_bits(), y.to_bits()]
        });
        assert_eq!(
            actual,
            expected.map(|point| point.map(f64::to_bits)),
            "{axis}, aligned={aligned}"
        );
    }
}
