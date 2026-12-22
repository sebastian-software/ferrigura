//! Merged edges, a prototype behind `elk.mergeEdges` (`docs/diagrams/flowchart.md#merged-edges`):
//! the edges that meet one side of a node alike run together into one line and one arrowhead,
//! and the edges that leave a side alike leave from one trunk and split later.
//!
//! ELK gives every edge a port of its own, and the default rendering bundles those ports 20 apart
//! in the middle of the side, so three edges into a node meet it as three parallel lines with three
//! arrowheads. After the layout, this step takes the edges that end at the same side of the same
//! node with the same stroke, classes, styles and arrowhead at that end, and no label. Each route
//! runs on past its last turn to the bus, the line where the member that turns closest to the node
//! turns, and along it to the trunk: the line of the member that runs straight into the node, or
//! else the middle of the side. One member, the lead, draws the trunk into the node and keeps the
//! arrowhead; every other member ends where it meets a line that is already drawn, so that no part
//! of the drawing is stroked twice:
//!
//! - the outermost member on each side of the trunk runs along the bus to the trunk and turns onto
//!   it with a rounded corner that ends where the corner meets the trunk;
//! - a member between the outermost one and the trunk turns onto the bus the same way, toward the
//!   trunk, where it meets the bus.
//!
//! Such an end is a join ([`Edge::joins`]): the route keeps a full corner's room past the turn, so
//! that the corner rounds as every other corner does, and the path stops where the corner ends.
//! The edges that leave a side are merged the same way, toward their source. An edge merges at one
//! of its ends only: its target's first.
//!
//! Labeled edges, invisible edges, self-loops, edges that end at a group, edges against the flow
//! of their side and routes that are not orthogonal keep their own routes. So does a group where
//! another edge meets the side between a member and the trunk, or runs on the bus or the trunk.
//! The step runs on the applied layout, in the renderer, not in the ELK port.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::unified::data::{Edge, Node};
use crate::unified::geom::Point;

/// How close two coordinates must be to count as one.
const EPSILON: f64 = 0.5;

/// The half width of the room that another edge's end keeps around the trunk: an end there would
/// run on the merged line.
const CLEARANCE: f64 = 10.0;

/// How far a rounded corner reaches along each of its two parts: [`crate::style::EDGE_RADIUS`]
/// over a right angle.
const CORNER: f64 = crate::style::TURN_ROOM / 2.0;

/// Merges the edges that meet one side of a node alike. `default_curve` is the curve of the edges
/// that name none; only rounded edges are merged.
pub fn merge_edges(edges: &mut [Edge], nodes: &[Node], default_curve: &str) {
    let boxes: HashMap<&str, &Node> = nodes
        .iter()
        .filter(|node| !node.is_group && node.x.is_some() && node.y.is_some())
        .map(|node| (node.id.as_str(), node))
        .collect();
    let eligible: Vec<bool> = edges
        .iter()
        .map(|edge| eligible(edge, &boxes, default_curve))
        .collect();
    let mut merged: BTreeSet<usize> = BTreeSet::new();
    // The targets first: a shared arrowhead saves the most.
    for at_start in [false, true] {
        let mut groups: BTreeMap<(String, Side, String), Vec<usize>> = BTreeMap::new();
        for (index, edge) in edges.iter().enumerate() {
            if !eligible[index] || merged.contains(&index) {
                continue;
            }
            let route = toward(edge, at_start);
            let Some(side) = side_of(&route) else {
                continue;
            };
            let (node, other) = if at_start {
                (&edge.start, &edge.end)
            } else {
                (&edge.end, &edge.start)
            };
            if !with_the_flow(boxes[node.as_str()], boxes[other.as_str()], side) {
                continue;
            }
            groups
                .entry((node.clone(), side, style_key(edge, at_start)))
                .or_default()
                .push(index);
        }
        for ((node_id, side, _), members) in groups {
            if members.len() < 2 {
                continue;
            }
            if let Some(done) =
                merge_group(edges, boxes[node_id.as_str()], side, &members, at_start)
            {
                merged.extend(done);
            }
        }
    }
}

/// Whether an edge may take part: an unlabeled, visible, rounded and orthogonal route between two
/// nodes that are not groups.
fn eligible(edge: &Edge, boxes: &HashMap<&str, &Node>, default_curve: &str) -> bool {
    edge.label.trim().is_empty()
        && edge.points.len() >= 2
        && edge.start != edge.end
        && edge.thickness != "invisible"
        && !edge.cubic_route
        && edge.curve.as_deref().unwrap_or(default_curve) == "rounded"
        && boxes.contains_key(edge.start.as_str())
        && boxes.contains_key(edge.end.as_str())
        && edge.terminals.is_empty()
        && orthogonal(&edge.points)
}

/// What must be equal for two ends to merge: the stroke, the classes, the styles, the animation
/// and the arrowhead at that end.
fn style_key(edge: &Edge, at_start: bool) -> String {
    let arrow = if at_start {
        &edge.arrow_type_start
    } else {
        &edge.arrow_type_end
    };
    [
        edge.thickness.as_str(),
        edge.pattern.as_str(),
        edge.classes.as_str(),
        &edge.css_compiled_styles.join(";"),
        &edge.style.join(";"),
        arrow,
        &format!("{:?}", edge.animate),
        edge.animation.as_deref().unwrap_or(""),
        edge.look.as_str(),
    ]
    .join("\u{1}")
}

/// Whether the other end of an edge lies on the side of `node` that the edge meets: an edge that
/// meets the top of its target comes from above. An edge against the flow is left alone.
fn with_the_flow(node: &Node, other: &Node, side: Side) -> bool {
    let (x, y) = (node.x.unwrap_or(0.0), node.y.unwrap_or(0.0));
    let (ox, oy) = (other.x.unwrap_or(0.0), other.y.unwrap_or(0.0));
    match side {
        Side::Top => oy < y,
        Side::Bottom => oy > y,
        Side::Left => ox < x,
        Side::Right => ox > x,
    }
}

/// One member's route toward the node, split at its last turn.
struct Member {
    index: usize,
    /// The route up to the corner before its last turn; the whole route for a straight one.
    kept: Vec<Point>,
    /// Where the member reaches the bus, along the side.
    drop: f64,
    /// Whether the route runs straight into the node.
    straight: bool,
}

/// Merges one group; returns its members, or `None` when it keeps its routes.
#[allow(clippy::too_many_lines)]
fn merge_group(
    edges: &mut [Edge],
    node: &Node,
    side: Side,
    members: &[usize],
    at_start: bool,
) -> Option<Vec<usize>> {
    let routes: Vec<(usize, Vec<Point>)> = members
        .iter()
        .map(|&index| (index, simplify(toward(&edges[index], at_start))))
        .collect();
    let first = &routes[0].1;
    let end_along = side.along(first[first.len() - 1]);
    // The bus runs where the member that turns closest to the node turns.
    let bus = routes
        .iter()
        .filter_map(|(_, route)| last_turn(route, side))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(along, _)| along)?;
    let ports: Vec<f64> = routes
        .iter()
        .filter_map(|(_, route)| route.last().map(|end| side.across(*end)))
        .collect();
    let mut split: Vec<Member> = Vec::new();
    for (index, route) in routes {
        let start = run_start(&route, side);
        if start == 0 {
            let drop = side.across(route[0]);
            split.push(Member {
                index,
                kept: route,
                drop,
                straight: true,
            });
            continue;
        }
        let kept = route[..start].to_vec();
        // The part before the last turn must run toward the node, as the last run does, so that it
        // can run on to the bus.
        let [.., before, last] = kept.as_slice() else {
            continue;
        };
        if (side.along(*last) - side.along(*before)) * (end_along - side.along(*last)) <= 0.0 {
            continue;
        }
        let drop = side.across(*last);
        split.push(Member {
            index,
            kept,
            drop,
            straight: false,
        });
    }
    let straight: Vec<f64> = split
        .iter()
        .filter(|member| member.straight)
        .map(|member| member.drop)
        .collect();
    let others = |member: &usize| !members.contains(member);
    // A member beyond another edge's end at this side would cross it on the bus.
    let fits = |member: &Member, middle: f64| {
        member.straight
            || !ends_between(edges, &node.id, side, member.drop, middle, &others)
                && (member.drop - middle).abs() >= CORNER
    };
    let middle = match straight.as_slice() {
        [axis] => *axis,
        // The middle of the side, or, where other edges keep it, the middle of the members' own
        // ends: the one that keeps more members.
        [] => {
            let center = side.across(Point::new(
                node.x.unwrap_or_default(),
                node.y.unwrap_or_default(),
            ));
            let own = ports.iter().sum::<f64>() / ports.len() as f64;
            // The center wins a tie: the last of the largest counts.
            [own, center]
                .into_iter()
                .filter(|&middle| !crowded(edges, &node.id, side, middle, &others))
                .map(|middle| {
                    let kept = split.iter().filter(|member| fits(member, middle)).count();
                    (middle, kept)
                })
                .max_by_key(|&(_, kept)| kept)?
                .0
        }
        _ => return None,
    };
    split.retain(|member| fits(member, middle));
    if split.len() < 2 {
        return None;
    }
    let low = split.iter().map(|m| m.drop).fold(middle, f64::min);
    let high = split.iter().map(|m| m.drop).fold(middle, f64::max);
    if runs_on(edges, side, bus, (low, high), &others)
        || runs_on(
            edges,
            side.turned(),
            middle,
            sorted(bus, end_along),
            &others,
        )
    {
        return None;
    }
    // Toward the node along the trunk, and toward the trunk along the bus.
    let inward = (end_along - bus).signum();
    let tail = crate::style::TURN_ROOM.min((end_along - bus).abs());
    let mut below: Vec<&Member> = split.iter().filter(|m| m.drop < middle - EPSILON).collect();
    let mut above: Vec<&Member> = split.iter().filter(|m| m.drop > middle + EPSILON).collect();
    below.sort_by(|a, b| a.drop.total_cmp(&b.drop));
    above.sort_by(|a, b| b.drop.total_cmp(&a.drop));
    let center = split.iter().find(|m| m.straight).map(|m| m.index);
    let lead = center.unwrap_or_else(|| {
        below
            .first()
            .or(above.first())
            .map_or(split[0].index, |m| m.index)
    });
    // A translucent stroke would show where a rounded join runs on the line it joins: such a
    // member ends square at the near edge of that line instead.
    let translucent = translucent_width(&edges[lead]);
    let mut routes: Vec<(usize, Vec<Point>, bool)> = Vec::new();
    for half in [&below, &above] {
        for (rank, member) in half.iter().enumerate() {
            let mut route = member.kept.clone();
            let toward_trunk = (middle - member.drop).signum();
            let joined = if rank > 0 {
                // Onto the bus, toward the trunk.
                if let Some(width) = translucent {
                    route.push(side.point(member.drop, (-inward).mul_add(width / 2.0, bus)));
                    false
                } else {
                    route.push(side.point(member.drop, bus));
                    route.push(side.point(
                        toward_trunk.mul_add(crate::style::TURN_ROOM, member.drop),
                        bus,
                    ));
                    true
                }
            } else if member.index == lead {
                route.push(side.point(member.drop, bus));
                route.push(side.point(middle, bus));
                route.push(side.point(middle, end_along));
                false
            } else if let Some(width) = translucent {
                route.push(side.point(member.drop, bus));
                route.push(side.point((-toward_trunk).mul_add(width / 2.0, middle), bus));
                false
            } else {
                route.push(side.point(member.drop, bus));
                route.push(side.point(middle, bus));
                route.push(side.point(middle, inward.mul_add(tail, bus)));
                true
            };
            routes.push((member.index, simplify(route), joined));
        }
    }
    let done: Vec<usize> = split.iter().map(|member| member.index).collect();
    for (index, route, joined) in routes {
        let edge = &mut edges[index];
        if at_start {
            edge.points = route.into_iter().rev().collect();
            edge.joins.0 = joined;
        } else {
            edge.points = route;
            edge.joins.1 = joined;
        }
        if index != lead {
            // The lead's arrowhead stands for all of them.
            if at_start {
                "none".clone_into(&mut edge.arrow_type_start);
            } else {
                "none".clone_into(&mut edge.arrow_type_end);
            }
        }
    }
    Some(done)
}

/// The stroke width of an edge whose style makes its stroke translucent: an `opacity` or a
/// `stroke-opacity` below 1 in its classes or its own style. `None` for an opaque stroke.
fn translucent_width(edge: &Edge) -> Option<f64> {
    let declarations = || {
        edge.css_compiled_styles
            .iter()
            .chain(&edge.style)
            .flat_map(|style| style.split(';'))
            .filter_map(|declaration| declaration.split_once(':'))
            .map(|(name, value)| {
                (
                    name.trim(),
                    value.trim().trim_end_matches("!important").trim(),
                )
            })
    };
    let translucent = declarations().any(|(name, value)| {
        matches!(name, "opacity" | "stroke-opacity")
            && value.parse::<f64>().is_ok_and(|opacity| opacity < 1.0)
    });
    if !translucent {
        return None;
    }
    let width = declarations()
        .filter(|(name, _)| *name == "stroke-width")
        .filter_map(|(_, value)| value.trim_end_matches("px").parse::<f64>().ok())
        .next_back();
    Some(width.unwrap_or(if edge.thickness == "thick" { 3.0 } else { 1.5 }))
}

/// The two numbers in ascending order.
fn sorted(a: f64, b: f64) -> (f64, f64) {
    if a <= b { (a, b) } else { (b, a) }
}

/// The ends of the other edges at `node`'s `side`.
fn ends_at<'a>(
    edges: &'a [Edge],
    node: &'a str,
    side: Side,
    others: &'a impl Fn(&usize) -> bool,
) -> impl Iterator<Item = f64> + 'a {
    edges
        .iter()
        .enumerate()
        .filter(move |(index, _)| others(index))
        .flat_map(move |(_, edge)| {
            [true, false].into_iter().filter_map(move |at_start| {
                let id = if at_start { &edge.start } else { &edge.end };
                if id != node {
                    return None;
                }
                let route = toward(edge, at_start);
                (side_of(&route) == Some(side))
                    .then(|| route.last().map(|end| side.across(*end)))
                    .flatten()
            })
        })
}

/// Whether another edge meets the side within [`CLEARANCE`] of `middle`.
fn crowded(
    edges: &[Edge],
    node: &str,
    side: Side,
    middle: f64,
    others: &impl Fn(&usize) -> bool,
) -> bool {
    ends_at(edges, node, side, others).any(|end| (end - middle).abs() < CLEARANCE)
}

/// Whether another edge meets the side between `drop` and `middle`.
fn ends_between(
    edges: &[Edge],
    node: &str,
    side: Side,
    drop: f64,
    middle: f64,
    others: &impl Fn(&usize) -> bool,
) -> bool {
    let (low, high) = sorted(drop, middle);
    ends_at(edges, node, side, others).any(|end| end > low - CLEARANCE && end < high + CLEARANCE)
}

/// Whether another edge has a part on the line `along` of `side` that overlaps `span` across it:
/// the merged line would run on it.
fn runs_on(
    edges: &[Edge],
    side: Side,
    along: f64,
    span: (f64, f64),
    others: &impl Fn(&usize) -> bool,
) -> bool {
    edges
        .iter()
        .enumerate()
        .filter(|(index, _)| others(index))
        .any(|(_, edge)| {
            edge.points.windows(2).any(|pair| {
                let (a, b) = (pair[0], pair[1]);
                (side.along(a) - along).abs() < EPSILON
                    && (side.along(b) - along).abs() < EPSILON
                    && {
                        let (low, high) = sorted(side.across(a), side.across(b));
                        low < span.1 - EPSILON && high > span.0 + EPSILON
                    }
            })
        })
}

/// The route of `edge` toward the end `at_start` names: reversed for the start.
fn toward(edge: &Edge, at_start: bool) -> Vec<Point> {
    if at_start {
        edge.points.iter().rev().copied().collect()
    } else {
        edge.points.clone()
    }
}

/// The side of a node a route meets at its last point, from the direction of its last segment.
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

    /// A side at a right angle to this one, whose `along` is this one's `across`.
    fn turned(self) -> Self {
        if self.vertical() {
            Self::Left
        } else {
            Self::Top
        }
    }

    /// The coordinate of a point along the side.
    fn across(self, point: Point) -> f64 {
        if self.vertical() { point.x } else { point.y }
    }

    /// The coordinate of a point across the side, toward or away from the node.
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
    let (before, end) = match route {
        [.., before, end] => (before, end),
        _ => return None,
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

/// The index where the straight run into the node starts: the last point of the route that is not
/// on the line of the last segment, plus one.
fn run_start(route: &[Point], side: Side) -> usize {
    let end = route[route.len() - 1];
    let mut start = route.len() - 1;
    while start > 0 && (side.across(route[start - 1]) - side.across(end)).abs() < EPSILON {
        start -= 1;
    }
    start
}

/// Where the route turns into its run into the node, and how far that is from the node: `None`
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
    use crate::unified::path::generate_rounded_path_joined;

    fn edge(start: &str, end: &str, points: &[(f64, f64)]) -> Edge {
        Edge {
            id: format!("L_{start}_{end}_0"),
            start: start.to_owned(),
            end: end.to_owned(),
            thickness: "normal".to_owned(),
            pattern: "solid".to_owned(),
            arrow_type_start: "none".to_owned(),
            arrow_type_end: "arrow_point".to_owned(),
            curve: Some("rounded".to_owned()),
            points: points.iter().map(|&(x, y)| Point::new(x, y)).collect(),
            ..Edge::default()
        }
    }

    fn node(id: &str, x: f64, y: f64) -> Node {
        Node {
            id: id.to_owned(),
            x: Some(x),
            y: Some(y),
            width: Some(60.0),
            height: Some(40.0),
            ..Node::default()
        }
    }

    /// Four sources above a target whose top is at y = 80: `D` and `A` on the left, `B` straight
    /// above, `C` on the right.
    fn fan_in() -> (Vec<Edge>, Vec<Node>) {
        let edges = vec![
            edge(
                "A",
                "T",
                &[(-100.0, 20.0), (-100.0, 50.0), (-20.0, 50.0), (-20.0, 80.0)],
            ),
            edge("B", "T", &[(0.0, 20.0), (0.0, 80.0)]),
            edge(
                "C",
                "T",
                &[(100.0, 20.0), (100.0, 50.0), (20.0, 50.0), (20.0, 80.0)],
            ),
            edge(
                "D",
                "T",
                &[(-200.0, 20.0), (-200.0, 40.0), (-40.0, 40.0), (-40.0, 80.0)],
            ),
        ];
        let nodes = vec![
            node("A", -100.0, 0.0),
            node("B", 0.0, 0.0),
            node("C", 100.0, 0.0),
            node("D", -200.0, 0.0),
            node("T", 0.0, 100.0),
        ];
        (edges, nodes)
    }

    /// The path an edge draws, as the painter writes it.
    fn drawn(edge: &Edge) -> String {
        generate_rounded_path_joined(
            &edge.points,
            crate::style::EDGE_RADIUS,
            (0.0, 0.0),
            edge.joins,
        )
    }

    /// The straight parts of a path `d`: from the pen to each `L`.
    fn straight_parts(d: &str) -> Vec<(Point, Point)> {
        let mut parts = Vec::new();
        let mut pen = Point::new(0.0, 0.0);
        let mut rest = d;
        while let Some(command) = rest.chars().next() {
            let next = rest[1..]
                .find(|c: char| c.is_ascii_alphabetic())
                .map_or(rest.len(), |at| at + 1);
            let numbers: Vec<f64> = rest[1..next]
                .split([',', ' '])
                .filter_map(|n| n.parse().ok())
                .collect();
            let to = Point::new(numbers[numbers.len() - 2], numbers[numbers.len() - 1]);
            if command == 'L' {
                parts.push((pen, to));
            }
            pen = to;
            rest = &rest[next..];
        }
        parts
    }

    /// How long two straight parts run on one line together.
    fn overlap((a, b): (Point, Point), (c, d): (Point, Point)) -> f64 {
        let on_line =
            |p: Point| ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)).abs() < 1e-6;
        if !on_line(c) || !on_line(d) {
            return 0.0;
        }
        // Along an axis-parallel line, the sum of the coordinates measures the distance.
        let along = |p: Point| p.x + p.y;
        let (low1, high1) = sorted(along(a), along(b));
        let (low2, high2) = sorted(along(c), along(d));
        (high1.min(high2) - low1.max(low2)).max(0.0)
    }

    #[test]
    fn merged_edges_end_on_the_trunk_and_share_one_arrowhead() {
        let (mut edges, nodes) = fan_in();
        merge_edges(&mut edges, &nodes, "rounded");
        // The straight edge is the trunk and keeps its route and its arrowhead.
        assert_eq!(edges[1].points, fan_in().0[1].points);
        assert_eq!(edges[1].arrow_type_end, "arrow_point");
        assert_eq!(edges[1].joins, (false, false));
        for index in [0, 2, 3] {
            assert_eq!(edges[index].arrow_type_end, "none", "{index}");
            assert!(edges[index].joins.1, "{index}");
        }
        // The outermost edges on both sides turn onto the trunk and end on it, at the same point.
        let end = |edge: &Edge| {
            let parts = drawn(edge);
            let tail = &parts[parts.rfind(' ').unwrap() + 1..];
            tail.to_owned()
        };
        assert_eq!(end(&edges[2]), end(&edges[3]));
        assert!(end(&edges[2]).starts_with("0,"), "{}", end(&edges[2]));
        // The inner one on the left turns onto the bus toward the trunk.
        assert_eq!(
            edges[0].points.last().map(|p| (p.x, p.y)),
            Some((-100.0 + crate::style::TURN_ROOM, 50.0))
        );
    }

    #[test]
    fn a_shared_segment_is_drawn_once() {
        let (mut edges, nodes) = fan_in();
        merge_edges(&mut edges, &nodes, "rounded");
        let parts: Vec<Vec<(Point, Point)>> = edges
            .iter()
            .map(|edge| straight_parts(&drawn(edge)))
            .collect();
        for (i, first) in parts.iter().enumerate() {
            for second in &parts[i + 1..] {
                for &a in first {
                    for &b in second {
                        assert!(overlap(a, b) < 1e-6, "{a:?} and {b:?} overlap");
                    }
                }
            }
        }
    }

    #[test]
    fn labeled_and_differently_styled_edges_keep_their_routes() {
        let labeled = |edge: &mut Edge| "maybe".clone_into(&mut edge.label);
        let dotted = |edge: &mut Edge| "dotted".clone_into(&mut edge.pattern);
        for change in [labeled, dotted] {
            let (mut edges, nodes) = fan_in();
            change(&mut edges[2]);
            let before = edges[2].clone();
            merge_edges(&mut edges, &nodes, "rounded");
            assert_eq!(edges[2].points, before.points);
            assert_eq!(edges[2].arrow_type_end, "arrow_point");
            assert_eq!(edges[2].joins, (false, false));
            // The ones alike on the other side still merge.
            assert!(edges[0].joins.1 && edges[3].joins.1);
            assert_eq!(edges[3].arrow_type_end, "none");
        }
    }

    #[test]
    fn an_edge_between_the_trunk_and_a_member_keeps_it_apart() {
        // `D`, dotted, ends between `A` and the trunk: `A` would cross it on the bus.
        let (mut edges, nodes) = fan_in();
        "dotted".clone_into(&mut edges[3].pattern);
        let before = edges.clone();
        merge_edges(&mut edges, &nodes, "rounded");
        assert_eq!(edges[0].points, before[0].points);
        assert_eq!(edges[3].points, before[3].points);
        // `C` on the other side merges into the trunk.
        assert!(edges[2].joins.1);
    }

    #[test]
    fn edges_that_leave_a_side_alike_leave_from_one_trunk() {
        // The mirror image of the fan-in: the source on top, the targets below.
        let reversed = |edge: &Edge| {
            let mut out = edge.clone();
            std::mem::swap(&mut out.start, &mut out.end);
            out.points = edge
                .points
                .iter()
                .map(|p| Point::new(p.x, 100.0 - p.y))
                .collect();
            out.points.reverse();
            out
        };
        let (fan, mut nodes) = fan_in();
        let mut edges: Vec<Edge> = fan.iter().map(reversed).collect();
        for node in &mut nodes {
            node.y = node.y.map(|y| 100.0 - y);
        }
        merge_edges(&mut edges, &nodes, "rounded");
        assert_eq!(edges[1].joins, (false, false));
        for index in [0, 2, 3] {
            assert!(edges[index].joins.0, "{index}");
            // Each still ends at its own target with its own arrowhead.
            assert_eq!(edges[index].arrow_type_end, "arrow_point", "{index}");
            assert_eq!(
                edges[index].points.last(),
                fan[index]
                    .points
                    .first()
                    .map(|p| Point::new(p.x, 100.0 - p.y))
                    .as_ref()
            );
        }
    }

    #[test]
    fn an_edge_against_the_flow_keeps_its_route() {
        // The source stands below the target, so an end on the target's top runs against the flow.
        let (mut edges, mut nodes) = fan_in();
        nodes[2].y = Some(200.0);
        let before = edges[2].clone();
        merge_edges(&mut edges, &nodes, "rounded");
        assert_eq!(edges[2].points, before.points);
        assert_eq!(edges[2].arrow_type_end, "arrow_point");
    }

    /// The fan-in with every point and node moved by `f`.
    fn moved(f: impl Fn(Point) -> Point) -> (Vec<Edge>, Vec<Node>) {
        let (mut edges, mut nodes) = fan_in();
        for edge in &mut edges {
            edge.points = edge.points.iter().map(|&p| f(p)).collect();
        }
        for node in &mut nodes {
            let p = f(Point::new(node.x.unwrap(), node.y.unwrap()));
            (node.x, node.y) = (Some(p.x), Some(p.y));
        }
        (edges, nodes)
    }

    /// Whether the merge gave `A`, `C` and `D` joins at their ends and left `B` as the trunk.
    fn merged_into_b(edges: &[Edge]) -> bool {
        edges[1].joins == (false, false)
            && edges[1].arrow_type_end == "arrow_point"
            && [0, 2, 3]
                .iter()
                .all(|&i| edges[i].joins.1 && edges[i].arrow_type_end == "none")
    }

    #[test]
    fn every_direction_merges_alike() {
        let directions: [fn(Point) -> Point; 4] = [
            |p| p,
            |p| Point::new(p.x, 100.0 - p.y),
            |p| Point::new(p.y, p.x),
            |p| Point::new(100.0 - p.y, p.x),
        ];
        for (index, direction) in directions.into_iter().enumerate() {
            let (mut edges, nodes) = moved(direction);
            merge_edges(&mut edges, &nodes, "rounded");
            assert!(merged_into_b(&edges), "{index}");
        }
    }

    #[test]
    fn without_a_straight_edge_the_outermost_one_draws_the_trunk() {
        let (mut edges, nodes) = fan_in();
        edges.remove(1);
        merge_edges(&mut edges, &nodes, "rounded");
        // `D`, the outermost on the left, runs into the middle of the node.
        assert_eq!(edges[2].arrow_type_end, "arrow_point");
        assert_eq!(edges[2].points.last(), Some(&Point::new(0.0, 80.0)));
        assert!(edges[0].joins.1 && edges[1].joins.1);
        assert_eq!(
            edges[1].points.last(),
            Some(&Point::new(0.0, 50.0 + crate::style::TURN_ROOM))
        );
    }

    #[test]
    fn a_taken_middle_moves_the_trunk_to_the_members_own_middle() {
        let (mut edges, mut nodes) = fan_in();
        // `B` carries a label and meets the middle; an edge into the left side does not count.
        "label".clone_into(&mut edges[1].label);
        edges.push(edge("L", "T", &[(-200.0, 100.0), (-30.0, 100.0)]));
        // An edge without a route does not meet a side.
        edges.push(edge("L", "T", &[]));
        nodes.push(node("L", -200.0, 100.0));
        merge_edges(&mut edges, &nodes, "rounded");
        // `C` would cross `B` on the bus and stays apart; `A` and `D` merge left of `B`.
        assert_eq!(edges[2].joins, (false, false));
        assert!(edges[0].joins.1 && !edges[3].joins.1);
        assert_eq!(edges[3].arrow_type_end, "arrow_point");
        let end = edges[3].points.last().unwrap();
        assert!(end.x < 0.0 && end.x > -40.0, "{end:?}");
    }

    #[test]
    fn a_group_with_no_free_middle_keeps_its_routes() {
        let (mut edges, nodes) = fan_in();
        "label".clone_into(&mut edges[1].label);
        let mut taken = edges[1].clone();
        taken.points = vec![Point::new(-13.0, 20.0), Point::new(-13.0, 80.0)];
        edges[1].points = vec![Point::new(0.0, 20.0), Point::new(0.0, 80.0)];
        edges[2].points = vec![
            Point::new(100.0, 20.0),
            Point::new(100.0, 50.0),
            Point::new(20.0, 50.0),
            Point::new(20.0, 80.0),
        ];
        edges.push(taken);
        let before = edges.clone();
        merge_edges(&mut edges, &nodes, "rounded");
        assert_eq!(edges[0].points, before[0].points);
        assert_eq!(edges[3].points, before[3].points);
    }

    #[test]
    fn two_straight_edges_keep_their_routes() {
        let straight = |x: f64| edge("B", "T", &[(x, 20.0), (x, 80.0)]);
        // Two straight edges alone have no bus, and with a third they have no single trunk.
        let (fan, nodes) = fan_in();
        for mut edges in [
            vec![straight(-10.0), straight(10.0)],
            vec![fan[0].clone(), straight(-10.0), straight(10.0)],
        ] {
            let before = edges.clone();
            merge_edges(&mut edges, &nodes, "rounded");
            for (edge, was) in edges.iter().zip(&before) {
                assert_eq!(edge.points, was.points);
            }
        }
    }

    #[test]
    fn an_edge_on_the_bus_keeps_the_group_apart() {
        let (mut edges, mut nodes) = fan_in();
        edges.push(edge(
            "X",
            "Y",
            &[
                (-150.0, -40.0),
                (-150.0, 50.0),
                (-60.0, 50.0),
                (-60.0, 200.0),
            ],
        ));
        nodes.extend([node("X", -150.0, -60.0), node("Y", -60.0, 220.0)]);
        let before = edges.clone();
        merge_edges(&mut edges, &nodes, "rounded");
        for index in [0, 2, 3] {
            assert_eq!(edges[index].points, before[index].points, "{index}");
        }
    }

    #[test]
    fn a_translucent_stroke_ends_square_at_the_edge_of_the_line_it_meets() {
        for (thickness, style, width) in [
            ("normal", "stroke-opacity:0.5", 1.5),
            ("thick", "opacity: 0.4 !important", 3.0),
            ("normal", "stroke-opacity:0.5;stroke-width:4px", 4.0),
        ] {
            let (mut edges, nodes) = fan_in();
            for edge in &mut edges {
                thickness.clone_into(&mut edge.thickness);
                edge.style = vec![style.to_owned()];
            }
            merge_edges(&mut edges, &nodes, "rounded");
            // `A` meets the bus from above, `C` the trunk from the right.
            assert_eq!(
                edges[0].points.last(),
                Some(&Point::new(-100.0, 50.0 - width / 2.0))
            );
            assert_eq!(edges[2].points.last(), Some(&Point::new(width / 2.0, 50.0)));
            assert!(edges.iter().all(|edge| edge.joins == (false, false)));
            assert_eq!(edges[2].arrow_type_end, "none");
        }
        // An opacity of 1 is opaque.
        let (mut edges, nodes) = fan_in();
        for edge in &mut edges {
            edge.style = vec!["stroke-opacity:1".to_owned()];
        }
        merge_edges(&mut edges, &nodes, "rounded");
        assert!(merged_into_b(&edges));
    }

    #[test]
    fn routes_that_cannot_run_on_to_the_bus_keep_theirs() {
        let (fan, nodes) = fan_in();
        let cases: [&[(f64, f64)]; 5] = [
            // A diagonal part.
            &[(-100.0, 20.0), (-20.0, 80.0)],
            // A last part of no length.
            &[
                (-100.0, 20.0),
                (-100.0, 50.0),
                (-20.0, 50.0),
                (-20.0, 80.0),
                (-20.0, 80.0),
            ],
            // A route that leaves its source across the flow.
            &[(-60.0, 50.0), (-20.0, 50.0), (-20.0, 80.0)],
            // A route that runs away from the node before it turns.
            &[(-100.0, 40.0), (-100.0, 30.0), (-20.0, 30.0), (-20.0, 80.0)],
            // A route that would turn onto the trunk too close to it.
            &[(-10.0, 20.0), (-10.0, 50.0), (-20.0, 50.0), (-20.0, 80.0)],
        ];
        for (index, case) in cases.into_iter().enumerate() {
            let mut edges = vec![edge("A", "T", case), fan[1].clone()];
            let before = edges.clone();
            merge_edges(&mut edges, &nodes, "rounded");
            assert_eq!(edges[0].points, before[0].points, "{index}");
            assert_eq!(edges[0].arrow_type_end, "arrow_point", "{index}");
        }
    }

    #[test]
    fn members_on_both_sides_meet_the_bus_in_order() {
        let (mut edges, mut nodes) = fan_in();
        edges.push(edge(
            "E",
            "T",
            &[(300.0, 20.0), (300.0, 45.0), (40.0, 45.0), (40.0, 80.0)],
        ));
        nodes.push(node("E", 300.0, 0.0));
        merge_edges(&mut edges, &nodes, "rounded");
        // `E` is the outermost on the right and runs along the bus; `C` joins it.
        assert_eq!(
            edges[2].points.last(),
            Some(&Point::new(100.0 - crate::style::TURN_ROOM, 50.0))
        );
        assert!(edges[4].joins.1);
        assert_eq!(
            edges[4].points[edges[4].points.len() - 2],
            Point::new(0.0, 50.0)
        );
    }

    #[test]
    fn the_middle_of_the_side_wins_when_it_keeps_as_many_members() {
        // Without `B`, a labeled edge right of the middle keeps `C` apart either way.
        let (mut edges, nodes) = fan_in();
        "label".clone_into(&mut edges[1].label);
        edges[1].points = vec![Point::new(12.0, 20.0), Point::new(12.0, 80.0)];
        merge_edges(&mut edges, &nodes, "rounded");
        assert_eq!(edges[3].points.last(), Some(&Point::new(0.0, 80.0)));
        assert_eq!(edges[2].joins, (false, false));
    }

    #[test]
    fn the_members_own_middle_wins_when_it_keeps_more() {
        // An end at -12 keeps `A` and `D` off the middle of the side, but not off their own.
        let (mut fan, mut nodes) = fan_in();
        let mut edges = vec![fan.remove(0), fan.remove(2)];
        edges[0].points = vec![
            Point::new(-100.0, 20.0),
            Point::new(-100.0, 50.0),
            Point::new(-60.0, 50.0),
            Point::new(-60.0, 80.0),
        ];
        edges[1].points = vec![
            Point::new(-200.0, 20.0),
            Point::new(-200.0, 40.0),
            Point::new(-80.0, 40.0),
            Point::new(-80.0, 80.0),
        ];
        let mut blocker = edge("X", "T", &[(-12.0, 20.0), (-12.0, 80.0)]);
        "label".clone_into(&mut blocker.label);
        edges.push(blocker);
        nodes.push(node("X", -12.0, 0.0));
        merge_edges(&mut edges, &nodes, "rounded");
        assert!(edges[0].joins.1);
        assert_eq!(edges[1].points.last(), Some(&Point::new(-70.0, 80.0)));
    }
}
