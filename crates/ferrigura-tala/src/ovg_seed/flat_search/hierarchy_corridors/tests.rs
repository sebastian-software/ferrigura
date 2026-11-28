// SPDX-License-Identifier: MPL-2.0
// Mirrors D2 b463ea5, internal/routing/hierarchy_corridors_test.go.

use super::*;
use crate::ovg_seed::flat_search::{OrdinaryEdge, PortShape};

pub(super) fn rect([x, y, width, height]: [i32; 4]) -> NodeGeometry {
    NodeGeometry {
        id: String::new(),
        x: x.into(),
        y: y.into(),
        width: width.into(),
        height: height.into(),
    }
}

pub(super) fn points(coords: &[[i32; 2]]) -> Vec<Point> {
    coords
        .iter()
        .map(|&[x, y]| Point {
            x: x.into(),
            y: y.into(),
        })
        .collect()
}

pub(super) fn edge(owners: [usize; 2], source: &str) -> OrdinaryEdge {
    OrdinaryEdge {
        owners,
        arrowheads: [source.to_owned(), "triangle".into()],
        appearance: Default::default(),
        invisible: false,
    }
}

fn check(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    labels: &[bool],
    shapes: &[PortShape],
) {
    let metadata: Vec<_> = shapes
        .iter()
        .map(|&shape| HierarchyRouteNode {
            group: Some(0),
            tree: false,
            automatic_port: shape == PortShape::Square,
        })
        .collect();
    let mut incident = vec![Vec::new(); nodes.len()];
    for (index, edge) in edges.iter().enumerate() {
        for owner in edge.owners {
            incident[owner].push(index);
        }
    }
    refine_hierarchy_corridors(
        HierarchyRoutes {
            obstacles: RouteObstacles {
                nodes,
                edges,
                shapes: Some(shapes),
                parents: &[],
            },
            labeled_edges: labels,
            nodes: &metadata,
            incident: &incident,
        },
        paths,
        &[],
        &mut 200_000,
    )
    .unwrap();
}

#[test]
fn keeps_perimeter_clearance_in_both_orientations() {
    for swap in [false, true] {
        let mut nodes = [[0, 239, 104, 64], [388, 353, 104, 64], [776, 296, 104, 64]];
        let mut before = [[52, 303], [52, 468], [828, 468], [828, 360]];
        let mut after = [[52, 303], [52, 457], [828, 457], [828, 360]];
        if swap {
            for node in &mut nodes {
                node.swap(0, 1);
                node.swap(2, 3);
            }
            for point in before.iter_mut().chain(&mut after) {
                point.swap(0, 1);
            }
        }
        let mut paths = [points(&before)];
        check(
            &nodes.map(rect),
            &[edge([0, 2], "none")],
            &mut paths,
            &[false],
            &[PortShape::Square; 3],
        );
        assert_eq!(paths[0], points(&after));
    }
}

#[test]
fn straightens_facing_box_ports_only_when_clear_and_automatic() {
    for variant in 0..5 {
        let mut nodes = vec![rect([290, 624, 63, 66]), rect([260, 780, 62, 66])];
        let mut edges = vec![edge([0, 1], "none")];
        let original = points(&[[313, 690], [313, 735], [286, 735], [286, 780]]);
        let mut paths = vec![original.clone()];
        if variant == 1 {
            nodes.push(rect([297, 748, 26, 12]));
        }
        if variant == 4 {
            nodes.push(rect([400, 660, 40, 40]));
            edges.push(edge([2, 1], "none"));
            paths.push(points(&[[400, 680], [309, 680], [309, 780]]));
        }
        let mut shape = vec![PortShape::Square; nodes.len()];
        if variant == 3 {
            shape[1] = PortShape::Diamond;
        }
        let mut labels = vec![false; edges.len()];
        labels[0] = variant == 2;
        check(&nodes, &edges, &mut paths, &labels, &shape);
        let expected = if variant == 0 {
            points(&[[313, 690], [313, 780]])
        } else {
            original
        };
        assert_eq!(paths[0], expected, "variant {variant}");
    }
}

#[test]
fn separates_only_a_long_unmarked_departure_with_ink_clearance() {
    for variant in 0..5 {
        let mut nodes = vec![
            rect([584, 153, 120, 120]),
            rect([795, 0, 115, 66]),
            rect([999, 76, 114, 66]),
        ];
        if variant == 4 {
            nodes.push(rect([686, 111, 2, 2]));
        }
        let edges = [
            edge([0, 1], "none"),
            edge([0, 2], if variant == 1 { "triangle" } else { "none" }),
        ];
        let other = if variant == 3 { 642 } else { 644 };
        let y = if variant == 2 { 125 } else { 109 };
        let original = points(&[[644, 153], [644, y], [999, y]]);
        let mut paths = [
            points(&[[other, 153], [other, 44], [795, 44]]),
            original.clone(),
        ];
        check(
            &nodes,
            &edges,
            &mut paths,
            &[false; 2],
            &vec![PortShape::Square; nodes.len()],
        );
        let expected = if variant == 0 {
            points(&[[684, 153], [684, y], [999, y]])
        } else {
            original
        };
        assert_eq!(paths[1], expected, "variant {variant}");
    }
}
