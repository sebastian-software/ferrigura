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
//! middle, and into the class. Where a class, a label or another edge is in the way, the bus takes
//! the line where the next one turns. Where no line is free for every child, one that cannot reach
//! the bus, such as one whose edge leads around a class, meets the line into the parent where its
//! own edge turns. Where one child stands straight below its parent, its line takes the
//! place of the middle, so that the bus meets it without a step. Where another edge meets the class
//! near the middle of the side, the triangle stands in the middle of its edges' ends instead; a
//! side where that place or every line for the bus is taken, a route that is not orthogonal, and an
//! end with a cardinality or an edge with a label are left alone.
//! The step runs on the applied layout, in the renderer, not in the ELK port.

use std::collections::BTreeMap;

use crate::unified::data::{Edge, Node};
use crate::unified::geom::Point;
use crate::unified::terminal::{label_box, segment_hits_box};

/// How close two coordinates must be to count as one.
const EPSILON: f64 = 0.5;

/// The half width of the room that another edge's end keeps around the middle of the side: closer
/// than this, its marker would touch the triangle.
const CLEARANCE: f64 = 16.0;

/// How close to the line of the bus another edge may run beside it: closer, the two read as one.
const APART: f64 = 8.0;

/// The room a line keeps to the classes, namespaces and labels it passes.
const GAP: f64 = 4.0;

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
        // The bus runs where the edge that turns closest to the class turns, unless something stands
        // in the way of the new lines there.
        let mut buses: Vec<(f64, f64)> = routes
            .iter()
            .filter_map(|route| last_turn(route, side))
            .collect();
        buses.sort_by(|a, b| a.1.total_cmp(&b.1));
        let others: Vec<&Edge> = edges
            .iter()
            .enumerate()
            .filter(|(index, _)| !members.iter().any(|(member, _)| member == index))
            .map(|(_, edge)| edge)
            .collect();
        let onto = |bus: f64, index: usize, route: &[Point]| {
            let (from, merged) = merge(route, side, bus, middle)?;
            let clear = merged[from..].windows(2).all(|part| {
                !crosses(&edges[index], (part[0], part[1]), edges, nodes)
                    && !beside(side, (part[0], part[1]), &others)
            });
            clear.then(|| simplify(merged))
        };
        let tree = |bus: f64, apart: bool| {
            let route = |(&(index, _), route): (&(usize, bool), &Vec<Point>)| {
                onto(bus, index, route).or_else(|| {
                    let (own, _) = last_turn(route, side).filter(|_| apart)?;
                    onto(own, index, route)
                })
            };
            members
                .iter()
                .zip(&routes)
                .map(route)
                .collect::<Option<Vec<_>>>()
        };
        // Where no line is free for all of them, an edge that cannot reach the bus meets the line
        // into the class where it turns itself.
        let Some(merged) = [false, true]
            .into_iter()
            .find_map(|apart| buses.iter().find_map(|&(bus, _)| tree(bus, apart)))
        else {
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

/// The route with its end moved to `middle` of the side, and the index of the point where it
/// leaves the old one: the part before its last turn runs to the bus, along it to the middle, and
/// into the class. A straight route turns onto the bus. `None` where that part starts between the
/// bus and the class.
fn merge(route: &[Point], side: Side, bus: f64, middle: f64) -> Option<(usize, Vec<Point>)> {
    let end = route[route.len() - 1];
    let start = run_start(route, side);
    if start == 0 && (side.across(end) - middle).abs() < EPSILON {
        return Some((0, route.to_vec()));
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
    Some((first, out))
}

/// Whether a part of the route of `edge` runs through a class or a namespace that is no end of the
/// edge and holds none, or through a label.
fn crosses(edge: &Edge, part: (Point, Point), edges: &[Edge], nodes: &[Node]) -> bool {
    let hit = |x: Option<f64>, y: Option<f64>, width: Option<f64>, height: Option<f64>| {
        let (Some(x), Some(y), Some(width), Some(height)) = (x, y, width, height) else {
            return false;
        };
        let bounds = label_box(Point::new(x, y), width + 2.0 * GAP, height + 2.0 * GAP);
        segment_hits_box(part.0, part.1, bounds)
    };
    let own = |node: &Node| {
        [&edge.start, &edge.end]
            .into_iter()
            .any(|end| *end == node.id || (node.is_group && holds(node, end, nodes)))
    };
    nodes
        .iter()
        .any(|node| hit(node.x, node.y, node.width, node.height) && !own(node))
        || edges.iter().any(|other| {
            !other.label.is_empty() && hit(other.x, other.y, other.width, other.height)
        })
}

/// Whether the node `id` stands in `group`, or in a group inside it.
fn holds(group: &Node, id: &str, nodes: &[Node]) -> bool {
    let parent = |id: &str| {
        nodes
            .iter()
            .find(|node| node.id == id)?
            .parent_id
            .as_deref()
    };
    let mut at = parent(id);
    for _ in nodes {
        match at {
            Some(inside) if inside != group.id => at = parent(inside),
            _ => break,
        }
    }
    at == Some(&group.id)
}

/// Whether one of `others` runs along a part of a route, so close that the two read as one line.
/// Along the bus, it also keeps the room of a marker beside its ends.
fn beside(side: Side, part: (Point, Point), others: &[&Edge]) -> bool {
    let bus = (side.along(part.0) - side.along(part.1)).abs() < EPSILON;
    let room = if bus { CLEARANCE } else { 0.0 };
    // A point as its place along the part and its distance from it.
    let place = |point: Point| {
        if bus {
            (side.across(point), side.along(point) - side.along(part.0))
        } else {
            (side.along(point), side.across(point) - side.across(part.0))
        }
    };
    let (from, to) = (place(part.0).0, place(part.1).0);
    others
        .iter()
        .flat_map(|edge| edge.points.windows(2))
        .any(|run| {
            let ((a, near), (b, far)) = (place(run[0]), place(run[1]));
            near.abs() < APART
                && far.abs() < APART
                && a.min(b) < from.max(to) + room
                && a.max(b) > from.min(to) - room
        })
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

    /// The points of the routes of `edges` after the step.
    fn merged(mut edges: Vec<Edge>, nodes: &[Node]) -> Vec<Vec<(f64, f64)>> {
        merge_generalizations(&mut edges, nodes);
        edges
            .iter()
            .map(|edge| edge.points.iter().map(|point| (point.x, point.y)).collect())
            .collect()
    }

    #[test]
    fn a_child_does_not_run_back_to_a_bus() {
        // The first child stands at 60, so it cannot turn at 70, where the second one does, and the
        // second one cannot turn at 50, where another edge runs on its side: each keeps its turn.
        let routes = merged(
            vec![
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
            ],
            &[node("P", 0.0, 0.0)],
        );
        assert_eq!(
            routes[..2],
            [
                [(0.0, 20.0), (0.0, 50.0), (-80.0, 50.0), (-80.0, 60.0)],
                [(0.0, 20.0), (0.0, 70.0), (80.0, 70.0), (80.0, 100.0)],
            ]
        );
    }

    /// Where the edge of `B` turns, which leads around the place of `A`, from x = -130 to -30 and
    /// y = 100 to 140, beside `nodes` and a label with its center at `label`.
    fn around(nodes: &[Node], label: Option<(f64, f64)>) -> f64 {
        let mut all = vec![node("P", 0.0, 0.0)];
        all.extend_from_slice(nodes);
        let mut edges = vec![
            edge(
                "P",
                "A",
                &[(-10.0, 20.0), (-10.0, 50.0), (-80.0, 50.0), (-80.0, 100.0)],
            ),
            edge(
                "P",
                "B",
                &[(10.0, 20.0), (10.0, 160.0), (-60.0, 160.0), (-60.0, 200.0)],
            ),
        ];
        edges.extend(label.map(|(x, y)| Edge {
            label: "label".to_owned(),
            x: Some(x),
            y: Some(y),
            width: Some(40.0),
            height: Some(20.0),
            ..Edge::default()
        }));
        let routes = merged(edges, &all);
        assert_eq!(routes[0][..2], [(0.0, 20.0), (0.0, 50.0)]);
        assert_eq!(routes[1][0], (0.0, 20.0));
        assert_eq!(routes[1][2], (-60.0, routes[1][1].1));
        routes[1][1].1
    }

    #[test]
    fn an_edge_around_a_class_or_a_label_does_not_run_through_it() {
        // Nothing stands in the way of the line of `B` up to the bus.
        assert_eq!(around(&[], None), 50.0);
        assert_eq!(around(&[], Some((-90.0, 120.0))), 50.0);
        // The class or the label it leads around does.
        assert_eq!(around(&[node("A", -80.0, 120.0)], None), 160.0);
        assert_eq!(around(&[], Some((-80.0, 120.0))), 160.0);
    }

    #[test]
    fn an_edge_leaves_only_the_namespaces_of_its_ends() {
        let group = |id: &str, parent: Option<&str>| Node {
            is_group: true,
            parent_id: parent.map(str::to_owned),
            width: Some(30.0),
            ..node(id, -60.0, 120.0)
        };
        let child = |parent: &str| Node {
            parent_id: Some(parent.to_owned()),
            ..node("B", -60.0, 220.0)
        };
        let (outer, inner) = (group("outer", None), group("inner", Some("outer")));
        assert_eq!(around(&[outer.clone(), child("outer")], None), 50.0);
        assert_eq!(
            around(&[outer.clone(), inner.clone(), child("inner")], None),
            50.0
        );
        assert_eq!(around(&[outer, inner, child("outer")], None), 160.0);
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
