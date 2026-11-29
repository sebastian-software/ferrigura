// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/state_hash_test.go.

use crate::layout_graph::scoring_hash::StateHash;

struct Node {
    id: i64,
    geometry: Option<[u64; 4]>,
    incidents: usize,
}

#[test]
fn graph_score_state_hash_matches_go_fnv_and_unpositioned_sentinel() {
    let mut nodes = large_graph();
    let geometry = nodes[3].geometry.as_mut().unwrap();
    geometry[0] = 0.0_f64.to_bits();
    geometry[1] = f64::INFINITY.to_bits();
    nodes[4].geometry.as_mut().unwrap()[2] = 0x7ff8_0000_0000_0001;
    nodes[5].id = -7;
    let abductions = [
        (0, [Some(1), None, Some(2), None]),
        (0, [Some(6), Some(3), Some(-7), Some(4)]),
    ];
    let mut digested = 0xcbf2_9ce4_8422_2325_u64;
    for costs in [[15.0, 0.0, 0.0, 0.0], [15.0, 1.5, 0.25, 7.0]] {
        for flags in 0..8 {
            for moves in [&[][..], abductions.as_slice()] {
                let actual = graph_hash(flags, costs, &nodes, moves);
                assert_eq!(actual, reference_hash(flags, costs, &nodes, moves));
                digested = (digested ^ actual).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    assert_eq!(digested, 0x72fa_5b86_29b6_7835);
    nodes[7].geometry = None;
    assert_eq!(graph_hash(0, [15.0, 0.0, 0.0, 0.0], &nodes, &[]), 0);
}

fn graph_hash(
    flags: u8,
    costs: [f64; 4],
    nodes: &[Node],
    abductions: &[(i64, [Option<i64>; 4])],
) -> u64 {
    nodes
        .iter()
        .try_fold(StateHash::header(flags, costs), |hash, node| {
            hash.node(
                node.id,
                node.geometry,
                std::iter::repeat_n(0, node.incidents),
            )
        })
        .map_or(0, |hash| hash.finish(abductions.iter().copied()))
}

fn reference_hash(
    flags: u8,
    costs: [f64; 4],
    nodes: &[Node],
    abductions: &[(i64, [Option<i64>; 4])],
) -> u64 {
    let mut bytes = vec![flags];
    for cost in costs {
        bytes.extend(cost.to_le_bytes());
    }
    for node in nodes {
        let Some(geometry) = node.geometry else {
            return 0;
        };
        bytes.extend(node.id.to_le_bytes());
        for value in geometry {
            bytes.extend(value.to_le_bytes());
        }
        bytes.resize(bytes.len() + node.incidents * 8, 0);
    }
    for (edge, endpoints) in abductions {
        bytes.extend(edge.to_le_bytes());
        for endpoint in endpoints.iter().flatten() {
            bytes.extend(endpoint.to_le_bytes());
        }
    }
    bytes
        .into_iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

fn large_graph() -> Vec<Node> {
    let mut nodes = vec![Node {
        id: 1000,
        geometry: Some([-600.0, -500.0, 400.0, 300.0].map(f64::to_bits)),
        incidents: 0,
    }];
    for i in 0..150_i32 {
        let (x, y) = if i % 25 == 3 {
            (-580 + i % 5 * 40, -480 + i % 3 * 30)
        } else {
            (i % 15 * 60, i / 15 * 45 + i % 4 * 3)
        };
        let values = [x, y, 20 + i % 7, 10 + i % 3].map(|value| f64::from(value).to_bits());
        let slot = nodes.len();
        nodes.push(Node {
            id: i64::from(i + 1),
            geometry: Some(values),
            incidents: 0,
        });
        if i > 0 {
            nodes[slot - 1].incidents += 1;
            nodes[slot].incidents += 1;
        }
        if i >= 17 && i % 4 == 1 {
            nodes[slot - 17].incidents += 1;
            nodes[slot].incidents += 1;
        }
    }
    nodes[0].incidents += 1;
    nodes[1].incidents += 1;
    nodes
}
