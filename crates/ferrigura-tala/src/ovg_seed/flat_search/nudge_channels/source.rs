// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/nudge_channels.go.

use super::*;
use crate::layout_graph::source_views::route_stage::stable_source_route_sort;

#[derive(Clone, Copy)]
pub(crate) struct ChannelEdge {
    pub(crate) fixed_port: bool,
    pub(crate) curve: bool,
    pub(crate) loop_edge: bool,
    pub(crate) tree_endpoint: bool,
}

pub(crate) struct SourceChannelAxis {
    inner: Problem,
    axis: MoveAxis,
}

impl SourceChannelAxis {
    pub(crate) fn build(
        nodes: &[NodeGeometry],
        edges: &[ChannelEdge],
        paths: &[Vec<Point>],
        horizontal: bool,
        work: &mut impl RouteScan,
    ) -> Result<Self, Error> {
        let axis = if horizontal { MoveAxis::X } else { MoveAxis::Y };
        let mut segments = Vec::new();
        for (route, path) in paths.iter().enumerate() {
            work.step()?;
            for (first, pair) in path.windows(2).enumerate() {
                work.step()?;
                if axis.coordinate(pair[0]) != axis.coordinate(pair[1]) {
                    continue;
                }
                let second = first + 1;
                let run = [axis.projection(pair[0]), axis.projection(pair[1])];
                let (ordered, run) = if run[0] < run[1] {
                    ([first, second], run)
                } else {
                    ([second, first], [run[1], run[0]])
                };
                segments.push(Segment {
                    ends: ordered.map(|point| RoutePoint { route, point }),
                    wall: Wall {
                        position: axis.coordinate(pair[0]),
                        run,
                    },
                    locked: first == 0 || second + 1 == path.len(),
                });
            }
        }
        let mut locked_edges = vec![false; paths.len()];
        for (route, (edge, path)) in edges.iter().zip(paths).enumerate() {
            work.step()?;
            let [first, .., last] = path.as_slice() else {
                continue;
            };
            locked_edges[route] = edge.curve
                || edge.loop_edge
                || edge.tree_endpoint
                || (!edge.fixed_port
                    && ((first.x - last.x).abs() == 1.0 || (first.y - last.y).abs() == 1.0));
            for leg in path.windows(2) {
                work.step()?;
                let (a, b) = (leg[0], leg[1]);
                locked_edges[route] |= (a.x != b.x && a.y != b.y) || a == b;
            }
        }

        // The source scans unit-box corners while visiting groups, after
        // building their pairwise union. Its work must occur in that order.
        let mut inner =
            build_source_channel_groups(nodes, paths, segments, &locked_edges, axis, work)?;
        inner.arcs = channel_arcs(&inner.groups, work)?;
        Ok(Self { inner, axis })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.inner.groups.is_empty()
    }

    pub(crate) fn apply<W: RouteScan>(
        &self,
        paths: &mut [Vec<Point>],
        curves: &[bool],
        blocked: impl Fn(usize, Point, Point, &mut W) -> Result<bool, Error>,
        work: &mut W,
    ) -> Result<bool, Error> {
        apply_problem(
            paths,
            &self.inner,
            self.axis,
            work,
            &safety::Policy::Source {
                curves,
                blocked: &blocked,
            },
        )
    }
}

fn build_source_channel_groups(
    nodes: &[NodeGeometry],
    paths: &[Vec<Point>],
    segments: Vec<Segment>,
    locked_edges: &[bool],
    axis: MoveAxis,
    work: &mut impl RouteScan,
) -> Result<Problem, Error> {
    let groups = group_segments(
        nodes,
        segments,
        axis,
        work,
        |segment, work| {
            let route = segment.ends[0].route;
            segment.locked |= locked_edges[route];
            for node in nodes {
                work.step()?;
                if node.width == 1.0
                    && node.height == 1.0
                    && segment.ends.iter().any(|point| {
                        let point = paths[point.route][point.point];
                        (point.x == node.x || point.x == node.x + 1.0)
                            && (point.y == node.y || point.y == node.y + 1.0)
                    })
                {
                    segment.locked = true;
                }
            }
            Ok(())
        },
        |order, groups, work| {
            stable_source_route_sort(order, |a, b| groups[a].position < groups[b].position, work)
        },
    )?;
    Ok(Problem {
        groups,
        arcs: Vec::new(),
    })
}
