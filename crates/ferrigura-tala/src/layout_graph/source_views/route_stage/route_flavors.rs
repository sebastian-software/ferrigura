// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,ovg_edge_router}.go.

use std::cmp::Ordering;

use super::ovg::source_ovg_distance;
use super::{GraphArena, ViewId};
use crate::fast_hash::{FastBuildHasher, FastHashMap, FastHashSet};
use crate::layout_graph::geometry::{go_min, interval_gap, placement_precision_compare};
use crate::{Error, Point};

#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) mod proof;
pub(super) mod workers;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum SourceRouteFlavor {
    ShortestToLongest,
    LongestToShortest,
    Default,
    TopDownLeftRight,
}

impl SourceRouteFlavor {
    pub(crate) fn as_go_str(self) -> &'static str {
        match self {
            Self::ShortestToLongest => "ShortestToLongest",
            Self::LongestToShortest => "LongestToShortest",
            Self::Default => "Default",
            Self::TopDownLeftRight => "TopDownLeftRight",
        }
    }
}

pub(crate) struct SourceRouteFlavorResponse<T> {
    pub(crate) flavor: SourceRouteFlavor,
    pub(crate) result: Result<SourceRouteFlavorCandidate<T>, SourceRouteFlavorError>,
}

pub(crate) struct SourceRouteFlavorCandidate<T> {
    pub(crate) distance: f64,
    pub(crate) value: T,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SourceRouteFlavorError {
    AggregateLimit,
    SearchLimit,
    Other(Error),
    NoResponses,
    WorkerPanic(SourceRouteFlavor),
}

impl SourceRouteFlavorError {
    pub(crate) fn into_layout_error(self) -> Error {
        match self {
            Self::AggregateLimit | Self::SearchLimit => Error::WorkLimit,
            Self::Other(error) => error,
            Self::NoResponses => Error::InvalidGraph,
            Self::WorkerPanic(flavor) => Error::InternalInvariant(match flavor {
                SourceRouteFlavor::ShortestToLongest => "edge routing flavor ShortestToLongest",
                SourceRouteFlavor::LongestToShortest => "edge routing flavor LongestToShortest",
                SourceRouteFlavor::Default => "edge routing flavor Default",
                SourceRouteFlavor::TopDownLeftRight => "edge routing flavor TopDownLeftRight",
            }),
        }
    }
}

/// Filters joined responses in the worker declaration order supplied by the caller.
pub(crate) fn successful_source_route_flavor_responses<T>(
    responses: Vec<SourceRouteFlavorResponse<T>>,
) -> Result<FastHashMap<SourceRouteFlavor, SourceRouteFlavorCandidate<T>>, SourceRouteFlavorError> {
    let mut successful = FastHashMap::with_capacity_and_hasher(responses.len(), FastBuildHasher);
    let mut first_error = None;
    for response in responses {
        match response.result {
            Ok(candidate) => {
                successful.insert(response.flavor, candidate);
            }
            Err(SourceRouteFlavorError::AggregateLimit) => {
                return Err(SourceRouteFlavorError::AggregateLimit);
            }
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    if successful.is_empty() {
        Err(first_error.unwrap_or(SourceRouteFlavorError::NoResponses))
    } else {
        Ok(successful)
    }
}

/// Visits candidates in declaration order when they improve the accepted score.
/// The callback can apply
/// the source's optional tree-caption constraints using the winner's guard.
pub(crate) fn select_source_route_flavor<T>(
    flavors: &[SourceRouteFlavor],
    successful: &mut FastHashMap<SourceRouteFlavor, SourceRouteFlavorCandidate<T>>,
    mut admissible: impl FnMut(&mut T) -> Result<bool, SourceRouteFlavorError>,
) -> Result<Option<SourceRouteFlavor>, SourceRouteFlavorError> {
    let mut least_distance = f64::INFINITY;
    let mut winner = None;
    for &flavor in flavors {
        let Some(candidate) = successful.get_mut(&flavor) else {
            continue;
        };
        if placement_precision_compare(candidate.distance, least_distance) == Ordering::Less
            && admissible(&mut candidate.value)?
        {
            least_distance = candidate.distance;
            winner = Some(flavor);
        }
    }
    Ok(winner)
}

impl GraphArena {
    pub(crate) fn source_route_flavors(&self, view: ViewId) -> &'static [SourceRouteFlavor] {
        use SourceRouteFlavor::{Default, LongestToShortest, ShortestToLongest, TopDownLeftRight};
        if self
            .view(view)
            .nodes
            .first()
            .is_some_and(|&node| self.node_state[node].hierarchy.is_some())
        {
            &[TopDownLeftRight]
        } else {
            &[ShortestToLongest, LongestToShortest, Default]
        }
    }

    pub(crate) fn sort_source_route_edges(
        &self,
        flavor: SourceRouteFlavor,
        edges: &mut [usize],
        clustered: &FastHashSet<usize>,
    ) -> Result<(), Error> {
        let endpoints = |edge: usize| {
            let edge = &self.ordered_graph.edges[edge];
            [edge.from, edge.to]
        };
        for &edge in edges.iter() {
            self.ordered_graph
                .edges
                .get(edge)
                .ok_or(Error::InvalidGraph)?;
            if flavor != SourceRouteFlavor::Default
                && endpoints(edge).into_iter().any(|node| {
                    self.node_state
                        .get(node)
                        .and_then(|state| state.top_left)
                        .is_none()
                })
            {
                return Err(Error::InvalidGraph);
            }
        }

        match flavor {
            SourceRouteFlavor::ShortestToLongest | SourceRouteFlavor::LongestToShortest => {
                crate::go_sort::stable_sort_by(edges, |&a, &b| {
                    let a = self.source_route_edge_distance(a);
                    let b = self.source_route_edge_distance(b);
                    if flavor == SourceRouteFlavor::ShortestToLongest {
                        a < b
                    } else {
                        a > b
                    }
                });
            }
            SourceRouteFlavor::TopDownLeftRight => {
                crate::go_sort::stable_sort_by(edges, |&a, &b| {
                    self.route_ranked_edge_less(endpoints(a), endpoints(b))
                });
            }
            SourceRouteFlavor::Default => {}
        }

        let connected = |edge| {
            endpoints(edge)
                .into_iter()
                .any(|node| clustered.contains(&node))
        };
        crate::go_sort::stable_sort_by(edges, |&a, &b| connected(a) && !connected(b));
        Ok(())
    }

    fn route_ranked_edge_less(&self, mut a: [usize; 2], mut b: [usize; 2]) -> bool {
        let top_left = |node: usize| {
            self.node_state[node]
                .top_left
                .expect("positioned edge endpoint")
        };
        for pair in [&mut a, &mut b] {
            if top_left(pair[0]).y > top_left(pair[1]).y {
                pair.swap(0, 1);
            }
        }
        let [start_a, end_a] = a.map(top_left);
        let [start_b, end_b] = b.map(top_left);
        if start_a.y != start_b.y {
            start_a.y < start_b.y
        } else if a[0] != b[0] {
            start_a.x < start_b.x
        } else if end_a.y == end_b.y {
            end_a.x < end_b.x
        } else {
            end_a.y < end_b.y
        }
    }

    fn source_route_edge_distance(&self, edge: usize) -> f64 {
        let endpoints = &self.ordered_graph.edges[edge];
        let data = |node: usize| {
            let size = &self.ordered_graph.nodes[node];
            let point = self.node_state[node]
                .top_left
                .expect("positioned edge endpoint");
            (point, [size.width, size.height])
        };
        let (a, [aw, ah]) = data(endpoints.from);
        let (b, [bw, bh]) = data(endpoints.to);
        let gaps = Point {
            x: interval_gap([a.x, a.x + aw], [b.x, b.x + bw]),
            y: interval_gap([a.y, a.y + ah], [b.y, b.y + bh]),
        };
        let normalized_center_gap = |a: f64, a_size: f64, b: f64, b_size: f64| {
            let center = |start, size| source_multiply_add(size, 0.5, start);
            (center(a, a_size) - center(b, b_size)).abs() / (a_size + b_size)
        };
        let center = go_min(
            normalized_center_gap(a.x, aw, b.x, bw),
            normalized_center_gap(a.y, ah, b.y, bh),
        );
        source_multiply_add(
            center,
            0.05,
            source_ovg_distance(Point { x: 0.0, y: 0.0 }, gaps),
        )
    }
}

fn source_multiply_add(a: f64, b: f64, c: f64) -> f64 {
    if cfg!(target_arch = "aarch64") {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}
