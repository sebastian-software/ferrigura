// SPDX-License-Identifier: MPL-2.0
// Mirrors D2 b463ea5, internal/routing/hierarchy_fan_clearance_test.go.

use super::super::HierarchyRouteNode;
use super::super::tests::{edge, points, rect};
use super::*;
use crate::NodeGeometry;
use crate::ovg_seed::flat_search::RouteObstacles;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Variant {
    Detached,
    Obstacle,
    OutsideCaption,
    ForeignRoute,
    RoundedForeignCorner,
    Capacity,
    LabeledArrival,
}

struct Fixture {
    nodes: Vec<NodeGeometry>,
    edges: Vec<OrdinaryEdge>,
    paths: Vec<Vec<Point>>,
    label_boxes: Vec<Rectangle>,
    labeled_edges: Vec<bool>,
}

impl Fixture {
    fn new(variant: Variant) -> Self {
        let hub = if variant == Variant::Capacity {
            [0, 128, 40, 24]
        } else {
            [0, 100, 40, 80]
        };
        let mut nodes = vec![rect(hub)];
        let mut edges = Vec::new();
        let mut paths = Vec::new();
        for x in [85, 140, 200, 260] {
            edges.push(edge([nodes.len(), 0], "none"));
            nodes.push(rect([x - 10, 0, 20, 20]));
            paths.push(points(&[[x, 20], [x, 140], [40, 140]]));
        }
        let mut label_boxes = Vec::new();
        match variant {
            Variant::Obstacle => nodes.push(rect([80, 105, 30, 20])),
            Variant::OutsideCaption => {
                nodes.push(rect([100, 75, 30, 20]));
                label_boxes.push(Rectangle {
                    x: 75.0,
                    y: 100.0,
                    width: 80.0,
                    height: 32.0,
                });
            }
            Variant::ForeignRoute => {
                nodes.extend([rect([400, 200, 30, 20]), rect([130, 230, 20, 20])]);
                edges.push(unmarked_edge([5, 6]));
                paths.push(points(&[
                    [400, 210],
                    [145, 210],
                    [145, 100],
                    [140, 100],
                    [140, 230],
                ]));
            }
            Variant::RoundedForeignCorner => {
                nodes.extend([rect([222, 71, 30, 20]), rect([263, 140, 20, 20])]);
                edges.push(unmarked_edge([5, 6]));
                paths.push(points(&[[235, 91], [235, 94], [263, 94], [263, 140]]));
            }
            Variant::Detached | Variant::Capacity | Variant::LabeledArrival => {
                nodes.push(rect([400, 200, 30, 20]));
            }
        }
        let mut labeled_edges = vec![false; edges.len()];
        labeled_edges[0] = variant == Variant::LabeledArrival;
        Self {
            nodes,
            edges,
            paths,
            label_boxes,
            labeled_edges,
        }
    }

    fn apply(&mut self, work: &mut usize) {
        let nodes: Vec<_> = (0..self.nodes.len())
            .map(|index| HierarchyRouteNode {
                group: (index <= 4).then_some(0),
                tree: false,
                automatic_port: index <= 4,
            })
            .collect();
        let mut incident = vec![Vec::new(); nodes.len()];
        for (index, edge) in self.edges.iter().enumerate() {
            for owner in edge.owners {
                incident[owner].push(index);
            }
        }
        refine_hierarchy_fan_ports(
            HierarchyRoutes {
                obstacles: RouteObstacles::flat(&self.nodes, &self.edges),
                labeled_edges: &self.labeled_edges,
                nodes: &nodes,
                incident: &incident,
            },
            &mut self.paths,
            &self.label_boxes,
            work,
        )
        .unwrap();
    }
}

fn unmarked_edge(owners: [usize; 2]) -> OrdinaryEdge {
    let mut connector = edge(owners, "none");
    connector.arrowheads[1] = "none".into();
    connector
}

#[test]
fn guards_the_fan_strip_against_nodes_captions_routes_corners_and_capacity() {
    for variant in [
        Variant::Detached,
        Variant::Obstacle,
        Variant::OutsideCaption,
        Variant::ForeignRoute,
        Variant::RoundedForeignCorner,
        Variant::Capacity,
        Variant::LabeledArrival,
    ] {
        let mut fixture = Fixture::new(variant);
        let before = fixture.paths.clone();
        fixture.apply(&mut 200_000);
        for (index, after) in fixture.paths[..4].iter().enumerate() {
            assert_eq!(after[0], before[index][0], "{variant:?}");
        }
        if variant == Variant::Detached {
            let actual: Vec<_> = fixture.paths[..4].iter().map(|path| path[2].y).collect();
            assert_eq!(actual, [108.0, 124.0, 140.0, 156.0]);
        } else {
            assert_eq!(fixture.paths, before, "{variant:?}");
        }
    }
}

#[test]
fn work_exhaustion_leaves_every_original_path_in_place() {
    let mut fixture = Fixture::new(Variant::Detached);
    let before = fixture.paths.clone();
    let mut work = 200_000;
    fixture.apply(&mut work);
    assert_ne!(fixture.paths, before);
    fixture.paths.clone_from(&before);
    fixture.apply(&mut (200_000 - work - 1));
    assert_eq!(fixture.paths, before);
}

#[test]
fn straight_arrival_moves_to_the_first_clear_gap_at_a_shared_arrow_port() {
    for blocked in [false, true] {
        let mut fixture = Fixture {
            nodes: [[0, 0, 50, 160], [250, 0, 50, 160], [30, 200, 50, 40]]
                .map(rect)
                .to_vec(),
            edges: vec![edge([0, 1], "none"), edge([2, 1], "none")],
            paths: vec![
                points(&[[50, 80], [250, 80]]),
                points(&[[80, 220], [120, 220], [120, 80], [250, 80]]),
            ],
            label_boxes: vec![],
            labeled_edges: vec![false; 2],
        };
        if blocked {
            fixture.nodes.push(rect([120, 30, 30, 20]));
        }
        let second = fixture.paths[1].clone();
        fixture.apply(&mut 200_000);
        let y = if blocked { 80 } else { 40 };
        assert_eq!(fixture.paths[0], points(&[[50, y], [250, y]]));
        assert_eq!(fixture.paths[1], second);
    }
}
