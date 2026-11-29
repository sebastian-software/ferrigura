// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/centered_branches_test.go.

use super::{CenteredBranchScenario, Deserialize, Direction, GraphArena, Point, observe};
use crate::quality::routes::classify_crossing;

#[derive(Deserialize)]
struct Row {
    name: String,
    input: CenteredBranchScenario,
}

fn cases() -> Vec<Row> {
    // Each named input is the measured selected seed in the live Go checker.
    serde_json::from_str(include_str!("testdata/workflows.json"))
        .expect("pinned Go workflow inputs")
}

fn horizontal(direction: Direction) -> bool {
    matches!(direction, Direction::Left | Direction::Right)
}

fn workflow_gaps(
    graph: &GraphArena,
    positions: &[(i64, [String; 2])],
    direction: Direction,
    roles: [&str; 3],
) -> [f64; 2] {
    let [fork, lane, join] = roles.map(|role| {
        let node = graph
            .ordered_graph
            .nodes
            .iter()
            .find(|node| node.label.as_ref().is_some_and(|label| label.text == role))
            .expect("named branch node");
        let p = decode(&positions.iter().find(|(id, _)| *id == node.id).unwrap().1);
        let (leading, extent) = if horizontal(direction) {
            (p.x, node.width)
        } else {
            (p.y, node.height)
        };
        let leading = if matches!(direction, Direction::Left | Direction::Top) {
            -leading - extent
        } else {
            leading
        };
        [leading, leading + extent]
    });
    [lane[0] - fork[1], join[0] - lane[1]]
}

fn decode([x, y]: &[String; 2]) -> Point {
    let value = |text| f64::from_bits(u64::from_str_radix(text, 16).unwrap());
    Point {
        x: value(x),
        y: value(y),
    }
}

fn connected_ports(
    graph: &GraphArena,
    routes: &[(i64, Vec<[String; 2]>)],
    node: usize,
) -> Vec<Point> {
    routes
        .iter()
        .filter_map(|(id, points)| {
            let edge = graph
                .ordered_graph
                .edges
                .iter()
                .find(|edge| edge.id == *id)
                .unwrap();
            if edge.from == node {
                points.first().map(decode)
            } else if edge.to == node {
                points.last().map(decode)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn source_centered_workflow_branches() {
    let inputs = cases();
    let mut seen = 0;
    for Row { name, input } in inputs {
        let roles = if name.ends_with("/nested") || name.ends_with("/reversed") {
            ["submit", "review", "approve"]
        } else if name.ends_with("/serial") {
            ["request", "fraud", "confirm"]
        } else {
            continue;
        };
        seen += 1;
        let direction = input.incumbent.direction.unwrap();
        let graph = input.incumbent.graph.arena().unwrap().0;
        let mut graph = graph;
        for (node, text) in graph
            .ordered_graph
            .nodes
            .iter_mut()
            .zip(&input.incumbent.node_text)
        {
            if let Some((label, text)) = node.label.as_mut().zip(text.as_ref()) {
                label.text.clone_from(text);
            }
        }
        let output = observe(input).unwrap();
        assert_eq!(output.status, "accepted", "{name}");
        let [before, after] = workflow_gaps(&graph, &output.geometry.positions, direction, roles);
        assert!(
            before > 0.0 && (before - after).abs() <= 1.0,
            "{name}: {before} / {after}"
        );
        let paths: Vec<Vec<Point>> = output
            .geometry
            .routes
            .iter()
            .map(|(_, path)| path.iter().map(decode).collect())
            .collect();
        for (index, path) in paths.iter().enumerate() {
            for segment in path.windows(2) {
                let (a, b) = (segment[0], segment[1]);
                assert_ne!(a, b, "{name}");
                assert!(a.x == b.x || a.y == b.y, "{name}");
                for other in paths
                    .iter()
                    .skip(index + 1)
                    .flat_map(|route| route.windows(2))
                {
                    assert!(!classify_crossing(a, b, other[0], other[1]).1, "{name}");
                }
            }
        }
    }
    assert_eq!(seen, 12);
}

#[test]
fn source_centered_branches_keep_authored_ranks_and_labels() {
    let names = [
        "forced-ranks",
        "edge-caption",
        "canvas",
        "edge-badge",
        "outside-text",
    ];
    let mut seen = 0;
    for Row { name, input } in cases() {
        if !names.contains(&name.as_str()) {
            continue;
        }
        seen += 1;
        let arena = input.incumbent.prepare().unwrap();
        let original = input.authored.prepare().unwrap();
        let result = arena
            .consider_source_centered_branches(&original, input.eligible, super::Cancellation::None)
            .unwrap();
        assert!(result.is_none(), "{name}");
        let [before, after] = workflow_gaps(
            &arena,
            &super::geometry(&arena).unwrap().positions,
            Direction::Bottom,
            ["A", "B", "F"],
        );
        assert_ne!(before, after, "{name}");
    }
    assert_eq!(seen, 5);
}

#[test]
fn source_centered_branches_preserve_ports_on_thin_shapes() {
    let mut seen = 0;
    for Row { name, input } in cases() {
        if !name.ends_with("/thin-cross") {
            continue;
        }
        seen += 1;
        let direction = input.incumbent.direction.unwrap();
        let arena = input.incumbent.prepare().unwrap();
        let (slot, node) = arena
            .ordered_graph
            .nodes
            .iter()
            .enumerate()
            .find(|(_, node)| {
                if horizontal(direction) {
                    node.height == 1.0
                } else {
                    node.width == 1.0
                }
            })
            .unwrap();
        let origin = arena.node_state[slot].top_left.unwrap();
        let routes = super::geometry(&arena).unwrap().routes;
        let ports = connected_ports(&arena, &routes, slot);
        assert_eq!(ports.len(), 2, "{name}");
        for p in ports {
            let at_x = p.x == origin.x || p.x == origin.x + node.width;
            let at_y = p.y == origin.y || p.y == origin.y + node.height;
            assert!(!(at_x && at_y), "{name}: {p:?}");
        }
        let original = input.authored.prepare().unwrap();
        assert!(
            arena
                .consider_source_centered_branches(
                    &original,
                    input.eligible,
                    super::Cancellation::None
                )
                .unwrap()
                .is_none(),
            "{name}"
        );
    }
    assert_eq!(seen, 4);
}

#[test]
fn source_centered_branch_side_ports_keep_half_pixels() {
    let mut seen = 0;
    for Row { name, input } in cases() {
        if !name.ends_with("/thin-fork") && !name.ends_with("/thin-join") {
            continue;
        }
        seen += 1;
        let direction = input.incumbent.direction.unwrap();
        let arena = input.incumbent.prepare().unwrap();
        let original = input.authored.prepare().unwrap();
        let (candidate, _) = arena
            .consider_source_centered_branches(&original, input.eligible, super::Cancellation::None)
            .unwrap()
            .expect("viable branch layout with thin flow axis");
        let (slot, node) = candidate
            .ordered_graph
            .nodes
            .iter()
            .enumerate()
            .find(|(_, node)| {
                if horizontal(direction) {
                    node.width == 1.0
                } else {
                    node.height == 1.0
                }
            })
            .unwrap();
        let origin = candidate.node_state[slot].top_left.unwrap();
        let expected = if horizontal(direction) {
            [
                Point {
                    x: origin.x + 0.5,
                    y: origin.y,
                },
                Point {
                    x: origin.x + 0.5,
                    y: origin.y + node.height,
                },
            ]
        } else {
            [
                Point {
                    x: origin.x,
                    y: origin.y + 0.5,
                },
                Point {
                    x: origin.x + node.width,
                    y: origin.y + 0.5,
                },
            ]
        };
        let routes = super::geometry(&candidate).unwrap().routes;
        let ports = connected_ports(&candidate, &routes, slot);
        assert_eq!(ports.len(), 2, "{name}");
        assert!(
            expected.into_iter().all(|port| ports.contains(&port)),
            "{name}: {ports:?}"
        );
    }
    assert_eq!(seen, 8);
}
