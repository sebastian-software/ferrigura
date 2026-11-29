// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/labeling/{placement,guard}.go.

#[cfg(any(test, feature = "oracle-probes"))]
use crate::Error;
use crate::Point;
#[cfg(any(test, feature = "oracle-probes"))]
use crate::geometry::Box;
#[cfg(any(test, feature = "oracle-probes"))]
use crate::layout_graph::LayoutGraph;
#[cfg(any(test, feature = "oracle-probes"))]
use crate::layout_graph::RoutingCluster;
use crate::route_output::Anchor;

#[cfg(any(test, feature = "oracle-probes"))]
use super::{LabelWork, PADDING};

#[derive(Clone, Copy)]
pub(crate) enum Endpoint {
    Source,
    Target,
}

impl Endpoint {
    pub(crate) fn opposite(self) -> Self {
        match self {
            Self::Source => Self::Target,
            Self::Target => Self::Source,
        }
    }

    pub(crate) fn segment(self, points: &[Point]) -> [Point; 2] {
        match self {
            Self::Source => [points[0], points[1]],
            Self::Target => [points[points.len() - 1], points[points.len() - 2]],
        }
    }

    pub(in crate::labeling) fn search_range(
        self,
        points: &[Point],
        length: f64,
        width: f64,
        height: f64,
    ) -> (f64, f64) {
        let [a, b] = self.segment(points);
        let (span, half_size) = if a.x == b.x {
            ((a.y - b.y).abs(), height / 2.0)
        } else {
            ((a.x - b.x).abs(), width / 2.0)
        };
        if span <= half_size {
            return (0.0, 1.0);
        }
        match self {
            Self::Source => (0.0, ((span - half_size) / length).min(1.0)),
            Self::Target => (((length - span + half_size) / length).max(0.0), 1.0),
        }
    }
}

pub(crate) struct ClusterSearch {
    pub endpoint: Endpoint,
    pub preference: Option<Anchor>,
    pub weighted_routes: Vec<usize>,
}

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) struct ClusterCaptions<'a> {
    groups: &'a [RoutingCluster],
    membership: &'a [Option<usize>],
    bodies: &'a [Box],
    outside_captions: &'a [Option<Box>],
}

#[cfg(any(test, feature = "oracle-probes"))]
impl<'a> ClusterCaptions<'a> {
    #[cfg(any(test, feature = "oracle-probes"))]
    pub(super) fn new(
        groups: &'a [RoutingCluster],
        membership: &'a [Option<usize>],
        bodies: &'a [Box],
        outside_captions: &'a [Option<Box>],
    ) -> Self {
        Self {
            groups,
            membership,
            bodies,
            outside_captions,
        }
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    pub(super) fn for_route(
        &self,
        graph: &LayoutGraph,
        paths: &[Vec<Point>],
        route: usize,
        use_cluster_preference: bool,
        work: &mut LabelWork<'_>,
    ) -> Result<Option<ClusterSearch>, Error> {
        let edge = &graph.edges[route];
        let (group, endpoint, member, adjacent) = if let Some(group) = self.membership[edge.from] {
            (group, Endpoint::Source, edge.from, edge.to)
        } else if let Some(group) = self.membership[edge.to] {
            (group, Endpoint::Target, edge.to, edge.from)
        } else {
            return Ok(None);
        };
        let members = &self.groups[group].members;
        let preference = if use_cluster_preference
            && path_is_shared(graph, paths, route, members, adjacent, endpoint, work)?
        {
            Some(self.preferred_anchor(members, member, adjacent, endpoint, work)?)
        } else {
            None
        };
        let mut weighted_routes = Vec::new();
        for (index, edge) in graph.edges.iter().enumerate() {
            let node = match endpoint {
                Endpoint::Source => edge.from,
                Endpoint::Target => edge.to,
            };
            if index != route && self.membership[node] == Some(group) {
                weighted_routes.push(index);
            }
        }
        Ok(Some(ClusterSearch {
            endpoint,
            preference,
            weighted_routes,
        }))
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    fn preferred_anchor(
        &self,
        members: &[usize],
        member: usize,
        adjacent: usize,
        endpoint: Endpoint,
        work: &mut LabelWork<'_>,
    ) -> Result<Anchor, Error> {
        let cluster = self.bounds(members, work)?;
        let adjacent = self.bodies[adjacent];
        let x = relative_axis(adjacent.x, adjacent.right(), cluster[0], cluster[2]);
        let y = relative_axis(adjacent.y, adjacent.bottom(), cluster[1], cluster[3]);
        let mut index = None;
        for (slot, &node) in members.iter().enumerate() {
            work.add(1)?;
            if node == member {
                index = Some(slot);
                break;
            }
        }
        let index = index.ok_or(Error::InvalidGraph)?;
        let midpoint = members.len() - 1;
        let upper_first = match (x, y) {
            (1, 0) | (0, -1) => Some(matches!(endpoint, Endpoint::Source)),
            (-1, 0) | (0, 1) => Some(matches!(endpoint, Endpoint::Target)),
            _ => None,
        };
        Ok(match upper_first {
            Some(_) if index * 2 == midpoint => Anchor::UnlockedMiddle,
            Some(upper_first) if (index * 2 < midpoint) == upper_first => Anchor::UnlockedTop,
            Some(_) => Anchor::UnlockedBottom,
            None => Anchor::UnlockedMiddle,
        })
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    fn bounds(&self, members: &[usize], work: &mut LabelWork<'_>) -> Result<[f64; 4], Error> {
        let mut hull = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for &member in members {
            work.add(1)?;
            let body = self.bodies[member];
            let mut box_edges = [body.x, body.y, body.right().round(), body.bottom().round()];
            if let Some(text) = self.outside_captions[member] {
                let text_edges = [text.x, text.y, text.right(), text.bottom()];
                for (side, (&text, edge)) in text_edges.iter().zip(&mut box_edges).enumerate() {
                    let is_min = side < 2;
                    let overflows = if is_min { text < *edge } else { text > *edge };
                    if overflows {
                        let boundary = self.on_boundary(body, members, side, work)?;
                        let pad = if boundary { PADDING } else { 2.0 * PADDING };
                        *edge = if is_min {
                            (text - pad).floor()
                        } else {
                            (text + pad).ceil()
                        };
                    }
                }
            }
            hull[0] = hull[0].min(box_edges[0]);
            hull[1] = hull[1].min(box_edges[1]);
            hull[2] = hull[2].max(box_edges[2]);
            hull[3] = hull[3].max(box_edges[3]);
        }
        Ok(hull)
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    fn on_boundary(
        &self,
        body: Box,
        members: &[usize],
        side: usize,
        work: &mut LabelWork<'_>,
    ) -> Result<bool, Error> {
        for &member in members {
            work.add(1)?;
            let other = self.bodies[member];
            let protrudes = match side {
                0 => other.x < body.x,
                1 => other.y < body.y,
                2 => other.right() > body.right(),
                _ => other.bottom() > body.bottom(),
            };
            if protrudes {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[cfg(any(test, feature = "oracle-probes"))]
fn relative_axis(start: f64, end: f64, other_start: f64, other_end: f64) -> i8 {
    if end < other_start {
        -1
    } else if other_end < start {
        1
    } else {
        0
    }
}

#[cfg(any(test, feature = "oracle-probes"))]
fn path_is_shared(
    graph: &LayoutGraph,
    paths: &[Vec<Point>],
    route: usize,
    members: &[usize],
    adjacent: usize,
    endpoint: Endpoint,
    work: &mut LabelWork<'_>,
) -> Result<bool, Error> {
    work.add(1)?;
    let terminal = endpoint.opposite();
    let first = terminal.segment(&paths[route]);
    for &member in members {
        work.add(1)?;
        for &other in &graph.nodes[member].incident_edges {
            work.add(1)?;
            let edge = &graph.edges[other];
            let peer = if edge.from == member {
                edge.to
            } else {
                edge.from
            };
            if other != route
                && peer == adjacent
                && intervals_overlap(first, terminal.segment(&paths[other]))
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub(crate) fn intervals_overlap([a, b]: [Point; 2], [c, d]: [Point; 2]) -> bool {
    if a.x == b.x && c.x == d.x && a.x == c.x {
        a.y.max(b.y) >= c.y.min(d.y) && c.y.max(d.y) >= a.y.min(b.y)
    } else if a.y == b.y && c.y == d.y && a.y == c.y {
        a.x.max(b.x) >= c.x.min(d.x) && c.x.max(d.x) >= a.x.min(b.x)
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::Cancellation;
    use crate::route_output::route_length;
    use crate::{Edge, Graph, Node};

    fn points(coordinates: [(f64, f64); 3]) -> Vec<Point> {
        coordinates
            .into_iter()
            .map(|(x, y)| Point { x, y })
            .collect()
    }

    #[test]
    fn cluster_label_percentage_search_range_is_mirror_invariant() {
        for (coordinates, end) in [
            ([(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)], 0.45),
            ([(0.0, 0.0), (-100.0, 0.0), (-100.0, 100.0)], 0.45),
            ([(0.0, 0.0), (0.0, 100.0), (100.0, 100.0)], 0.475),
            ([(0.0, 0.0), (0.0, -100.0), (100.0, -100.0)], 0.475),
        ] {
            let mut route = points(coordinates);
            let length = route_length(&route);
            assert_eq!(
                Endpoint::Source.search_range(&route, length, 20.0, 10.0),
                (0.0, end)
            );
            route.reverse();
            let (start, target_end) = Endpoint::Target.search_range(&route, length, 20.0, 10.0);
            assert!((start - (1.0 - end)).abs() < 1.0e-12);
            assert_eq!(target_end, 1.0);
        }
    }

    #[test]
    fn cluster_paths_require_overlapping_terminal_intervals_at_the_same_node() {
        let node = |id: &str| Node {
            id: id.into(),
            parent_id: None,
            direction: None,
            is_group: false,
            shape: "rect".into(),
            width: 10.0,
            height: 10.0,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        };
        let edge = |source: &str| Edge {
            id: source.into(),
            source: source.into(),
            target: "adjacent".into(),
            source_arrow: false,
            target_arrow: true,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        };
        let graph = LayoutGraph::translate(&Graph {
            direction: None,
            nodes: ["adjacent", "first", "second"]
                .into_iter()
                .map(node)
                .collect(),
            edges: ["first", "second"].into_iter().map(edge).collect(),
        })
        .unwrap();
        for (first, second, expect) in [
            (
                [(-10.0, 0.0), (0.0, 0.0), (0.0, 10.0)],
                [(10.0, 30.0), (0.0, 30.0), (0.0, 20.0)],
                false,
            ),
            (
                [(-10.0, 0.0), (0.0, 0.0), (0.0, 10.0)],
                [(10.0, 20.0), (0.0, 20.0), (0.0, 10.0)],
                true,
            ),
            (
                [(0.0, -10.0), (0.0, 0.0), (10.0, 0.0)],
                [(30.0, 10.0), (30.0, 0.0), (20.0, 0.0)],
                false,
            ),
            (
                [(0.0, -10.0), (0.0, 0.0), (10.0, 0.0)],
                [(20.0, 10.0), (20.0, 0.0), (10.0, 0.0)],
                true,
            ),
        ] {
            let paths = [points(first), points(second)];
            let mut work = LabelWork::new(Cancellation::None, 100).unwrap();
            assert_eq!(
                path_is_shared(&graph, &paths, 0, &[1, 2], 0, Endpoint::Source, &mut work),
                Ok(expect)
            );
        }
    }
}
