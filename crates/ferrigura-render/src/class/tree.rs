//! The inheritance tree of the default rendering (`docs/decisions/0023-the-default-rendering.md`):
//! the generalizations that meet a class on one side share one triangle in the middle of that side
//! and one line into it, and branch on a bus to their children, as a person draws an inheritance
//! tree.
//!
//! ELK gives every edge a port of its own, so two children of one parent would meet it at two
//! triangles side by side. After the layout, this step takes the edges with a triangle at the same
//! side of the same class, of the same line pattern (an inheritance and a realization are not
//! merged), and moves their ends to the middle of that side. Each route runs on past its last turn
//! to the bus, the line where the edge that turns closest to the class turns, along the bus to the
//! middle, and into the class. Where another edge runs along that line, the bus takes the line
//! where the next one turns. Where one child stands straight below its parent, its line takes the
//! place of the middle, so that the bus meets it without a step. Where another edge meets the class
//! near the middle of the side, the triangle stands in the middle of its edges' ends instead; a
//! side where that place or every line for the bus is taken, a route that is not orthogonal, and an
//! end with a cardinality or an edge with a label are left alone.
//! The step runs on the applied layout, in the renderer, not in the ELK port.

use std::collections::BTreeMap;

use crate::unified::data::{Edge, Node};
use crate::unified::geom::Point;

/// How close two coordinates must be to count as one.
const EPSILON: f64 = 0.5;

/// The half width of the room that another edge's end keeps around the middle of the side: closer
/// than this, its marker would touch the triangle.
const CLEARANCE: f64 = 16.0;

/// How close to the line of the bus another edge may run beside it: closer, the two read as one.
const APART: f64 = 8.0;

/// Merges the generalizations that meet one side of a class into one triangle and one line.
pub fn merge_generalizations(edges: &mut [Edge], nodes: &[Node]) {
    // The ends with a triangle, by their class, the side they meet and their pattern.
    let mut groups: BTreeMap<(String, Side, String), Vec<(usize, bool)>> = BTreeMap::new();
    for (index, edge) in edges.iter().enumerate() {
        if !edge.label.is_empty() || edge.points.len() < 2 || edge.start == edge.end {
            continue;
        }
        for at_start in [true, false] {
            let arrow = if at_start {
                &edge.arrow_type_start
            } else {
                &edge.arrow_type_end
            };
            if arrow != "extension" || has_terminal(edge, at_start) {
                continue;
            }
            let node = if at_start { &edge.start } else { &edge.end };
            let Some(side) = side_of(&toward(edge, at_start)) else {
                continue;
            };
            groups
                .entry((node.clone(), side, edge.pattern.clone()))
                .or_default()
                .push((index, at_start));
        }
    }
    for ((node_id, side, _), members) in groups {
        if members.len() < 2 {
            continue;
        }
        let Some(node) = nodes.iter().find(|node| node.id == node_id) else {
            continue;
        };
        let (Some(x), Some(y)) = (node.x, node.y) else {
            continue;
        };
        let routes: Vec<Vec<Point>> = members
            .iter()
            .map(|&(index, at_start)| toward(&edges[index], at_start))
            .collect();
        if !routes.iter().all(|route| orthogonal(route)) {
            continue;
        }
        // The middle of the side, or the line of the one child that stands straight below its
        // parent, which the bus then meets without a step.
        let straight: Vec<f64> = routes
            .iter()
            .filter(|route| run_start(route, side) == 0)
            .filter_map(|route| route.last().map(|end| side.across(*end)))
            .collect();
        let middle = match straight.as_slice() {
            [axis] => *axis,
            _ => {
                if side.vertical() {
                    x
                } else {
                    y
                }
            }
        };
        // Another edge that meets the side near its middle would run on the merged line. The
        // triangle then stands in the middle of its members' ends, where that is free.
        let crowded = |middle: f64| {
            edges.iter().enumerate().any(|(index, edge)| {
                [true, false].into_iter().any(|at_start| {
                    let id = if at_start { &edge.start } else { &edge.end };
                    if *id != node_id || members.contains(&(index, at_start)) {
                        return false;
                    }
                    let points = toward(edge, at_start);
                    side_of(&points) == Some(side)
                        && points
                            .last()
                            .is_some_and(|end| (side.across(*end) - middle).abs() < CLEARANCE)
                })
            })
        };
        let ends: Vec<f64> = routes
            .iter()
            .filter_map(|route| route.last().map(|end| side.across(*end)))
            .collect();
        let bundle = ends.iter().sum::<f64>() / ends.len() as f64;
        let middle = if !crowded(middle) {
            middle
        } else if straight.is_empty() && !crowded(bundle) {
            bundle
        } else {
            continue;
        };
        // The bus runs where the edge that turns closest to the class turns, unless another edge
        // runs there: the two would read as one line.
        let mut buses: Vec<(f64, f64)> = routes
            .iter()
            .filter_map(|route| last_turn(route, side))
            .collect();
        buses.sort_by(|a, b| a.1.total_cmp(&b.1));
        let taken = |bus: f64, span: (f64, f64)| {
            edges.iter().enumerate().any(|(index, edge)| {
                !members.iter().any(|&(member, _)| member == index)
                    && edge.points.windows(2).any(|part| {
                        let (a, b) = (side.across(part[0]), side.across(part[1]));
                        (side.along(part[0]) - bus).abs() < APART
                            && (side.along(part[1]) - bus).abs() < APART
                            && a.min(b) < span.1 + CLEARANCE
                            && a.max(b) > span.0 - CLEARANCE
                    })
            })
        };
        let Some(merged) = buses.iter().find_map(|&(bus, _)| {
            let merged = routes
                .iter()
                .map(|route| merge(route, side, bus, middle))
                .collect::<Option<Vec<_>>>()?;
            let on_bus = |point: &&Point| (side.along(**point) - bus).abs() < EPSILON;
            let span = merged.iter().flatten().filter(on_bus).fold(
                (middle, middle),
                |(from, to), point| {
                    let at = side.across(*point);
                    (from.min(at), to.max(at))
                },
            );
            (!taken(bus, span)).then_some(merged)
        }) else {
            continue;
        };
        for (&(index, at_start), route) in members.iter().zip(merged) {
            edges[index].points = if at_start {
                route.into_iter().rev().collect()
            } else {
                route
            };
        }
    }
}

/// Whether the end of `edge` carries a cardinality.
fn has_terminal(edge: &Edge, at_start: bool) -> bool {
    let text = if at_start {
        &edge.start_label_right
    } else {
        &edge.end_label_left
    };
    text.as_deref().is_some_and(|text| !text.is_empty())
}

/// The route of `edge` toward the end `at_start` names: reversed for the start.
fn toward(edge: &Edge, at_start: bool) -> Vec<Point> {
    if at_start {
        edge.points.iter().rev().copied().collect()
    } else {
        edge.points.clone()
    }
}

/// The side of a class a route meets at its last point, from the direction of its last segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

impl Side {
    /// Whether the side is the top or the bottom, which an edge meets running vertically.
    fn vertical(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }

    /// The coordinate of a point along the side.
    fn across(self, point: Point) -> f64 {
        if self.vertical() { point.x } else { point.y }
    }

    /// The coordinate of a point across the side, toward or away from the class.
    fn along(self, point: Point) -> f64 {
        if self.vertical() { point.y } else { point.x }
    }

    /// A point from its coordinates along the side and across it.
    fn point(self, across: f64, along: f64) -> Point {
        if self.vertical() {
            Point::new(across, along)
        } else {
            Point::new(along, across)
        }
    }
}

/// The side a route meets, when its last segment runs straight into it.
fn side_of(route: &[Point]) -> Option<Side> {
    let [.., before, end] = route else {
        return None;
    };
    if (before.x - end.x).abs() < EPSILON && (before.y - end.y).abs() >= EPSILON {
        Some(if before.y < end.y {
            Side::Top
        } else {
            Side::Bottom
        })
    } else if (before.y - end.y).abs() < EPSILON && (before.x - end.x).abs() >= EPSILON {
        Some(if before.x < end.x {
            Side::Left
        } else {
            Side::Right
        })
    } else {
        None
    }
}

/// The index where the straight run into the class starts: the last point of the route that is not
/// on the line of the last segment, plus one.
fn run_start(route: &[Point], side: Side) -> usize {
    let end = route[route.len() - 1];
    let mut start = route.len() - 1;
    while start > 0 && (side.across(route[start - 1]) - side.across(end)).abs() < EPSILON {
        start -= 1;
    }
    start
}

/// Where the route turns into its run into the class, and how far that is from the class: `None`
/// for a straight route.
fn last_turn(route: &[Point], side: Side) -> Option<(f64, f64)> {
    let start = run_start(route, side);
    if start == 0 {
        return None;
    }
    let end = route[route.len() - 1];
    let along = side.along(route[start]);
    Some((along, (along - side.along(end)).abs()))
}

/// The route with its end moved to `middle` of the side: the part before its last turn runs to the
/// bus, along it to the middle, and into the class. A straight route turns onto the bus. `None`
/// where that part starts between the bus and the class.
fn merge(route: &[Point], side: Side, bus: f64, middle: f64) -> Option<Vec<Point>> {
    let end = route[route.len() - 1];
    let start = run_start(route, side);
    if start == 0 && (side.across(end) - middle).abs() < EPSILON {
        return Some(route.to_vec());
    }
    let turn = start.saturating_sub(1);
    let first = run_start(&route[..=turn], side);
    let far = |along: f64| (along - side.along(end)).abs();
    if far(side.along(route[first])) < far(bus) - EPSILON {
        return None;
    }
    let mut out: Vec<Point> = route[..=first].to_vec();
    out.push(side.point(side.across(route[first]), bus));
    out.push(side.point(middle, bus));
    out.push(side.point(middle, side.along(end)));
    Some(simplify(out))
}

/// Whether the route is orthogonal: every segment runs along or across the side.
fn orthogonal(route: &[Point]) -> bool {
    route.windows(2).all(|pair| {
        (pair[0].x - pair[1].x).abs() < EPSILON || (pair[0].y - pair[1].y).abs() < EPSILON
    })
}

/// The route without repeated points and without points in the middle of a straight part.
fn simplify(route: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(route.len());
    for point in route {
        if out.last().is_some_and(|last| {
            (last.x - point.x).abs() < EPSILON && (last.y - point.y).abs() < EPSILON
        }) {
            continue;
        }
        if let [.., a, b] = out.as_slice() {
            let straight = ((a.x - b.x).abs() < EPSILON && (b.x - point.x).abs() < EPSILON)
                || ((a.y - b.y).abs() < EPSILON && (b.y - point.y).abs() < EPSILON);
            if straight {
                out.pop();
            }
        }
        out.push(point);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(start: &str, end: &str, points: &[(f64, f64)]) -> Edge {
        Edge {
            start: start.to_owned(),
            end: end.to_owned(),
            arrow_type_start: "extension".to_owned(),
            arrow_type_end: "none".to_owned(),
            pattern: "solid".to_owned(),
            points: points.iter().map(|&(x, y)| Point::new(x, y)).collect(),
            ..Edge::default()
        }
    }

    fn node(id: &str, x: f64, y: f64) -> Node {
        Node {
            id: id.to_owned(),
            x: Some(x),
            y: Some(y),
            width: Some(100.0),
            height: Some(40.0),
            ..Node::default()
        }
    }

    #[test]
    fn two_children_share_one_triangle_in_the_middle_of_their_parent() {
        // The parent's bottom is at y = 20; its children are below, left and right.
        let mut edges = vec![
            edge(
                "P",
                "A",
                &[(-10.0, 20.0), (-10.0, 50.0), (-80.0, 50.0), (-80.0, 100.0)],
            ),
            edge(
                "P",
                "B",
                &[(10.0, 20.0), (10.0, 60.0), (80.0, 60.0), (80.0, 100.0)],
            ),
        ];
        let nodes = [
            node("P", 0.0, 0.0),
            node("A", -80.0, 120.0),
            node("B", 80.0, 120.0),
        ];
        merge_generalizations(&mut edges, &nodes);
        let points = |edge: &Edge| -> Vec<(f64, f64)> {
            edge.points.iter().map(|point| (point.x, point.y)).collect()
        };
        assert_eq!(
            points(&edges[0]),
            [(0.0, 20.0), (0.0, 50.0), (-80.0, 50.0), (-80.0, 100.0)]
        );
        assert_eq!(
            points(&edges[1]),
            [(0.0, 20.0), (0.0, 50.0), (80.0, 50.0), (80.0, 100.0)]
        );
    }

    #[test]
    fn an_edge_in_the_middle_of_the_side_keeps_the_side_apart() {
        let mut edges = vec![
            edge(
                "P",
                "A",
                &[(-20.0, 20.0), (-20.0, 50.0), (-80.0, 50.0), (-80.0, 100.0)],
            ),
            edge(
                "P",
                "B",
                &[(20.0, 20.0), (20.0, 50.0), (80.0, 50.0), (80.0, 100.0)],
            ),
            Edge {
                arrow_type_start: "none".to_owned(),
                ..edge("P", "C", &[(0.0, 20.0), (0.0, 100.0)])
            },
        ];
        let before = edges[0].points.clone();
        let nodes = [node("P", 0.0, 0.0)];
        merge_generalizations(&mut edges, &nodes);
        assert_eq!(edges[0].points, before);
    }

    /// A part of `P` that hangs at `x` and turns at `along` on its way to `far`.
    fn part(x: f64, along: f64, far: f64) -> Edge {
        Edge {
            arrow_type_start: "composition".to_owned(),
            ..edge(
                "P",
                "C",
                &[(x, 20.0), (x, along), (far, along), (far, 100.0)],
            )
        }
    }

    /// The ends at `P` and the lines the bus turns on, of the two children of `P` whose edges meet
    /// it 20 apart, at -30 and -10, and turn at 50 and 70, beside `other`.
    fn beside(other: Edge) -> [(f64, f64); 2] {
        let mut edges = vec![
            edge(
                "P",
                "A",
                &[(-30.0, 20.0), (-30.0, 50.0), (-80.0, 50.0), (-80.0, 100.0)],
            ),
            edge(
                "P",
                "B",
                &[(-10.0, 20.0), (-10.0, 70.0), (80.0, 70.0), (80.0, 100.0)],
            ),
            other,
        ];
        merge_generalizations(&mut edges, &[node("P", 0.0, 0.0)]);
        [0, 1].map(|at: usize| (edges[at].points[0].x, edges[at].points[1].y))
    }

    #[test]
    fn a_triangle_keeps_clear_of_the_marker_beside_it() {
        // The part meets the class 20 from the middle, then 10 from it, where the triangle in the
        // middle would touch its diamond: the triangle goes to the middle of its own ends.
        assert_eq!(beside(part(20.0, 90.0, 160.0)), [(0.0, 50.0); 2]);
        assert_eq!(beside(part(10.0, 90.0, 160.0)), [(-20.0, 50.0); 2]);
    }

    #[test]
    fn the_bus_leaves_a_line_another_edge_runs_on() {
        // The line at 50, where the first child turns, is taken: the bus runs where the second
        // turns.
        assert_eq!(beside(part(30.0, 50.0, 160.0)), [(0.0, 70.0); 2]);
        // The other edge stands far off on that line, or runs a line's distance beside it.
        assert_eq!(beside(part(100.0, 50.0, 160.0)), [(0.0, 50.0); 2]);
        assert_eq!(beside(part(30.0, 40.0, 160.0)), [(0.0, 50.0); 2]);
        // Both lines are taken: the children keep their own.
        let across = Edge {
            arrow_type_start: "none".to_owned(),
            ..edge(
                "X",
                "Y",
                &[(-200.0, 50.0), (0.0, 50.0), (0.0, 70.0), (200.0, 70.0)],
            )
        };
        assert_eq!(beside(across), [(-30.0, 50.0), (-10.0, 70.0)]);
    }

    #[test]
    fn a_child_does_not_run_back_to_a_bus() {
        // The first child stands at 60, so it cannot turn at 70, where the second one does, and
        // the line at 50 is taken.
        let mut edges = vec![
            edge(
                "P",
                "A",
                &[(-30.0, 20.0), (-30.0, 50.0), (-80.0, 50.0), (-80.0, 60.0)],
            ),
            edge(
                "P",
                "B",
                &[(-10.0, 20.0), (-10.0, 70.0), (80.0, 70.0), (80.0, 100.0)],
            ),
            part(30.0, 50.0, 160.0),
        ];
        let before: Vec<Vec<Point>> = edges.iter().map(|edge| edge.points.clone()).collect();
        merge_generalizations(&mut edges, &[node("P", 0.0, 0.0)]);
        assert!(edges.iter().map(|edge| &edge.points).eq(&before));
    }

    #[test]
    fn the_children_of_a_class_at_the_right_meet_its_left_side() {
        // From left to right: two children stand left of their parent, whose left side is at 100;
        // the edges end there.
        let child = |points: &[(f64, f64)]| Edge {
            arrow_type_start: "none".to_owned(),
            arrow_type_end: "extension".to_owned(),
            ..edge("A", "P", points)
        };
        let mut edges = vec![
            child(&[(0.0, -50.0), (40.0, -50.0), (40.0, -10.0), (100.0, -10.0)]),
            child(&[(0.0, 50.0), (60.0, 50.0), (60.0, 10.0), (100.0, 10.0)]),
        ];
        merge_generalizations(&mut edges, &[node("P", 150.0, 0.0)]);
        for (edge, y) in edges.iter().zip([-50.0, 50.0]) {
            let points: Vec<(f64, f64)> = edge.points.iter().map(|p| (p.x, p.y)).collect();
            assert_eq!(points, [(0.0, y), (60.0, y), (60.0, 0.0), (100.0, 0.0)]);
        }
    }

    #[test]
    fn a_child_straight_below_is_the_trunk() {
        let mut edges = vec![
            edge("P", "A", &[(10.0, 20.0), (10.0, 100.0)]),
            edge(
                "P",
                "B",
                &[(-10.0, 20.0), (-10.0, 50.0), (-80.0, 50.0), (-80.0, 100.0)],
            ),
        ];
        merge_generalizations(&mut edges, &[node("P", 0.0, 0.0)]);
        let points = |edge: &Edge| -> Vec<(f64, f64)> {
            edge.points.iter().map(|point| (point.x, point.y)).collect()
        };
        assert_eq!(points(&edges[0]), [(10.0, 20.0), (10.0, 100.0)]);
        assert_eq!(
            points(&edges[1]),
            [(10.0, 20.0), (10.0, 50.0), (-80.0, 50.0), (-80.0, 100.0)]
        );
    }

    #[test]
    fn a_child_whose_edge_ends_in_the_middle_takes_the_bus_too() {
        let mut edges = vec![
            edge(
                "P",
                "A",
                &[(-20.0, 20.0), (-20.0, 50.0), (-80.0, 50.0), (-80.0, 100.0)],
            ),
            edge(
                "P",
                "B",
                &[(0.0, 20.0), (0.0, 70.0), (-40.0, 70.0), (-40.0, 100.0)],
            ),
        ];
        merge_generalizations(&mut edges, &[node("P", 0.0, 0.0)]);
        let turns: Vec<f64> = edges.iter().map(|edge| edge.points[1].y).collect();
        assert_eq!(turns, [50.0, 50.0]);
    }
}
