// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_construction_scaling_test.go.

use std::fmt::Write;

use super::*;
use crate::Point;
use crate::layout_graph::source_views::tests::arena;

fn hash(digest: &mut u64, words: impl IntoIterator<Item = u64>) {
    for word in words {
        *digest = (*digest ^ word).wrapping_mul(1_099_511_628_211);
    }
}

#[test]
fn source_ovg_scaling_preserves_ordered_vertices_links_and_resource_charges() {
    let mut actual = String::new();
    for count in [32_usize, 128, 256] {
        let columns = (count - 1).isqrt() + 1;
        let mut pairs = Vec::new();
        for slot in 0..count {
            if slot > 0 {
                pairs.push([slot - 1, slot]);
            }
            if slot >= columns {
                pairs.push([slot - columns, slot]);
            }
        }
        let mut graph = arena(count, &pairs);
        let view = graph.root();
        graph.containers_mut(view).clear();
        for (slot, node) in graph.ordered_graph.nodes.iter_mut().enumerate() {
            let column = slot % columns;
            let row = slot / columns;
            node.width = 60.0 + (slot % 3) as f64 * 20.0;
            node.height = 40.0 + (slot % 4) as f64 * 10.0;
            graph.node_state[slot].top_left = Some(Point {
                x: (column * 230 + (row % 3) * 23) as f64,
                y: (row * 180 + (column % 4) * 17) as f64,
            });
        }
        for edge in &mut graph.ordered_graph.edges {
            edge.target_arrow = false;
        }
        graph.compute_cell_size(view);
        let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
        let mut work =
            SourceOvgBuild::without_stage(Cancellation::None, OvgBuildLimits::default()).unwrap();
        let ovg = graph
            .build_source_ovg(view, &[], &mut work, &mut stage)
            .unwrap();
        let mut point_hash = 0xcbf2_9ce4_8422_2325;
        let mut edge_hash = point_hash;
        // D2 serializes the OVG in geometric order before fingerprinting.
        let mut slots = ovg.active.clone();
        slots.sort_by(|&a, &b| {
            let a = ovg.vertices[a].point;
            let b = ovg.vertices[b].point;
            a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y))
        });
        let mut indices = vec![None; ovg.vertices.len()];
        for (index, slot) in slots.into_iter().enumerate() {
            indices[slot] = Some(index as u64);
            let point = ovg.vertices[slot].point;
            hash(&mut point_hash, [point.x.to_bits(), point.y.to_bits()]);
        }
        let mut links: Vec<_> = ovg
            .edges
            .iter()
            .map(|edge| {
                [
                    indices[edge.ends[0]].unwrap(),
                    indices[edge.ends[1]].unwrap(),
                    edge.distance.to_bits(),
                ]
            })
            .collect();
        links.sort_unstable();
        for link in links {
            hash(&mut edge_hash, link);
        }
        let [candidates, nodes, edges, units] = work.usage();
        writeln!(
            &mut actual,
            "{count} {} {} {candidates} {nodes} {edges} {units} {point_hash:016x} {edge_hash:016x}",
            ovg.active.len(),
            ovg.edges.len(),
        )
        .unwrap();
    }
    assert_eq!(actual, include_str!("scaling.txt"));
}
