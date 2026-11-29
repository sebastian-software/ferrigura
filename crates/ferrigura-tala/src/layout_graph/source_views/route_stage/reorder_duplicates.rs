// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,standalone_route_guard}.go.

use super::{Error, GraphArena, SourceRouteGuard, ViewId};
use crate::go_sort;
use crate::layout_graph::geometry::source_orientation;
use crate::limits::Cancellation;

pub(super) const STAGE: &str = "ReorderDuplicates";

impl GraphArena {
    pub(crate) fn reorder_source_duplicates(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let mut work = SourceRouteGuard::unbounded(cancellation)?;
        self.reorder_source_duplicates_with_guard(view, &mut work)
    }

    pub(super) fn reorder_source_duplicates_with_guard(
        &mut self,
        view: ViewId,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let edges = self.view(view).edges.clone();
        self.reorder_source_duplicate_subset(&edges, work)
    }

    pub(super) fn reorder_source_duplicate_subset(
        &mut self,
        edges: &[usize],
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let mut routes = ReorderChanges {
            arena: self,
            changes: Vec::new(),
            complete: false,
        };
        for &edge in edges {
            work.step()?;
            if routes
                .arena
                .route_columns(edge)
                .into_iter()
                .any(|end| end.is_some())
                || !labeled(routes.arena, edge)
                || !is_straight(routes.arena, edge, work)?
            {
                continue;
            }
            let peers = duplicates(routes.arena, edge, edges, work)?;
            if peers.len() <= 1 {
                continue;
            }
            if let Some(outside) = outside_lane(routes.arena, edge, &peers, work)? {
                work.step()?;
                routes.change(Change::Exchange(edge, outside));
                let edges = &routes.arena.ordered_graph.edges;
                if edges[outside].from == edges[edge].to {
                    for reversed in [edge, outside] {
                        let length = routes.arena.port_path(reversed).len();
                        for left in 0..length / 2 {
                            work.step()?;
                            routes.change(Change::ReversePair(reversed, left, length - 1 - left));
                        }
                    }
                }
            }
        }
        work.finish()?;
        routes.complete = true;
        Ok(())
    }
}

fn duplicates(
    arena: &GraphArena,
    edge: usize,
    edges: &[usize],
    work: &mut SourceRouteGuard<'_>,
) -> Result<Vec<usize>, Error> {
    let record = &arena.ordered_graph.edges[edge];
    let [source, target] = [record.from, record.to];
    let overlaps = has_overlapping_end(arena, edge, work)?;
    let mut peers = Vec::new();
    for &other in edges {
        work.step()?;
        let peer = &arena.ordered_graph.edges[other];
        let endpoints = [peer.from, peer.to];
        if other == edge
            || (endpoints != [source, target] && endpoints != [target, source])
            || !is_straight(arena, other, work)?
        {
            continue;
        }
        if overlaps || has_overlapping_end(arena, other, work)? {
            let mut arrows = arena.source_line_arrowheads(edge);
            if peer.from == target {
                arrows.swap(0, 1);
            }
            if arena.source_line_arrowheads(other) != arrows {
                continue;
            }
        }
        peers.push(other);
    }
    Ok(peers)
}

fn outside_lane(
    arena: &GraphArena,
    edge: usize,
    peers: &[usize],
    work: &mut SourceRouteGuard<'_>,
) -> Result<Option<usize>, Error> {
    let mut source = Vec::with_capacity(peers.len() + 1);
    source.push(edge);
    for &peer in peers {
        work.step()?;
        source.push(peer);
    }
    let mut target = source.clone();
    reserve_sort(source.len(), work)?;
    reserve_sort(target.len(), work)?;
    let path = arena.port_path(edge);
    let start = path[0];
    let end = path[path.len() - 1];
    let along_x = end.y - start.y > end.x - start.x;
    let coord = |point: crate::Point| if along_x { point.x } else { point.y };
    go_sort::sort(&mut source, |a, b| {
        coord(arena.port_path(a)[0]) < coord(arena.port_path(b)[0])
    });
    go_sort::sort(&mut target, |a, b| {
        let last = |edge| {
            let path = arena.port_path(edge);
            coord(path[path.len() - 1])
        };
        last(a) < last(b)
    });
    for (&a, &b) in source.iter().zip(&target) {
        work.step()?;
        if a != b {
            return Ok(None);
        }
    }
    let mut current = None;
    for (index, &candidate) in source.iter().enumerate() {
        work.step()?;
        if candidate == edge {
            current = Some(index);
            break;
        }
    }
    if current == Some(0) || current == Some(source.len() - 1) {
        return Ok(None);
    }
    let [first, last] = [source[0], source[source.len() - 1]];
    Ok([last, first]
        .into_iter()
        .find(|&outside| !labeled(arena, outside)))
}

fn reserve_sort(length: usize, work: &mut SourceRouteGuard<'_>) -> Result<(), Error> {
    for _ in 0..usize::BITS - (length - 1).leading_zeros() {
        work.add(length as u64)?;
    }
    work.finish()
}

fn is_straight(
    arena: &GraphArena,
    edge: usize,
    work: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    let points = arena.port_path(edge);
    if points.len() < 2 {
        work.step()?;
        return Ok(false);
    }
    for triple in points.windows(3) {
        work.step()?;
        if source_orientation(triple[0], triple[1], triple[2]) != 0.0 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn has_overlapping_end(
    arena: &GraphArena,
    edge: usize,
    work: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    let record = &arena.ordered_graph.edges[edge];
    let points = arena.port_path(edge);
    let ends = [
        (record.from, points[0]),
        (record.to, points[points.len() - 1]),
    ];
    for (node, endpoint) in ends {
        for &neighbor in &arena.ordered_graph.nodes[node].incident_edges {
            work.step()?;
            if neighbor == edge {
                continue;
            }
            let path = arena.port_path(neighbor);
            let first = path.first().ok_or(Error::InvalidGraph)?;
            let last = path.last().expect("validated first point");
            if *first == endpoint || *last == endpoint {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn labeled(arena: &GraphArena, edge: usize) -> bool {
    arena.ordered_graph.edges[edge].label.is_some()
}

#[derive(Clone, Copy)]
enum Change {
    Exchange(usize, usize),
    ReversePair(usize, usize, usize),
}

impl Change {
    fn apply(self, arena: &mut GraphArena) {
        match self {
            Self::Exchange(a, b) => {
                let [Some(a), Some(b)] = arena.edge_routes.get_disjoint_mut([&a, &b]) else {
                    unreachable!("the duplicate routes have two straight paths");
                };
                std::mem::swap(a, b);
            }
            Self::ReversePair(edge, left, right) => {
                arena
                    .edge_routes
                    .get_mut(&edge)
                    .expect("swapped route")
                    .swap(left, right);
            }
        }
    }
}

struct ReorderChanges<'a> {
    arena: &'a mut GraphArena,
    changes: Vec<Change>,
    complete: bool,
}

impl ReorderChanges<'_> {
    fn change(&mut self, change: Change) {
        self.changes.push(change);
        change.apply(self.arena);
    }
}

impl Drop for ReorderChanges<'_> {
    fn drop(&mut self) {
        if !self.complete {
            // Exchanges and two-point reversals undo themselves. No route
            // storage is replaced and unwinding does not charge or poll work.
            for &change in self.changes.iter().rev() {
                change.apply(self.arena);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};

    use super::*;
    use crate::Point;
    use crate::limits::CancelReason;

    fn fixture(reverse: bool, labeled_last: bool) -> (GraphArena, ViewId) {
        let path = |x, flipped, label| {
            let mut endpoints = [0, 1];
            let mut points = [[x, 40], [x, 200]];
            if flipped {
                endpoints.reverse();
                points.reverse();
            }
            serde_json::json!({
                "endpoints": endpoints,
                "points": points.map(|[x,y]| serde_json::json!({ "x": x, "y": y })),
                "label": label
            })
        };
        let mut edges = [
            path(10, false, serde_json::Value::Null),
            path(30, reverse, serde_json::Value::Null),
            path(
                20,
                false,
                serde_json::json!({ "size": [20, 10], "anchor": "UNLOCKED_MIDDLE", "percentage": 0.5 }),
            ),
        ];
        if !labeled_last {
            edges.swap(1, 2);
        }
        let scenario: super::super::proof::SourceRouteStageScenario =
            serde_json::from_value(serde_json::json!({
                "graph": {
                    "nodes": [
                        { "id": 1, "size": [40, 40], "position": { "x": 0, "y": 0 } },
                        { "id": 2, "size": [40, 40], "position": { "x": 0, "y": 200 } }
                    ],
                    "edges": edges, "master": { "nodes": [0, 1], "edges": [0, 1, 2] },
                    "components": [], "obstacles": []
                },
                "clusters": [], "routeCapacities": [5, 9, 7], "limit": 100,
                "cancelAt": 0, "panicAt": 0
            }))
            .unwrap();
        scenario.arena().unwrap()
    }

    #[derive(Debug, PartialEq)]
    struct Route {
        backing: *const Point,
        capacity: usize,
        points: Vec<Point>,
    }

    fn routes(arena: &GraphArena) -> [Route; 3] {
        [0, 1, 2].map(|edge| {
            let path = &arena.edge_routes[&edge];
            Route {
                backing: path.as_ptr(),
                capacity: path.capacity(),
                points: path.to_vec(),
            }
        })
    }

    fn first_poll_after_swap(reverse: bool) -> usize {
        let (mut arena, view) = fixture(reverse, true);
        let polls = Cell::new(0);
        let poll = || {
            polls.set(polls.get() + 1);
            None
        };
        arena
            .reorder_source_duplicates(view, Cancellation::Poll(&poll))
            .unwrap();
        // The caption is last. The final poll follows both optional reversals.
        polls.get() - if reverse { 2 } else { 0 }
    }

    fn cancel_and_check(reverse: bool, labeled_last: bool, cancel_at: usize) {
        let (mut arena, view) = fixture(reverse, labeled_last);
        let before = routes(&arena);
        let polls = Cell::new(0);
        let cancel = || {
            polls.set(polls.get() + 1);
            (polls.get() == cancel_at).then_some(CancelReason::Cancelled)
        };
        assert_eq!(
            arena.reorder_source_duplicates(view, Cancellation::Poll(&cancel)),
            Err(Error::Cancelled)
        );
        assert_eq!(polls.get(), cancel_at);
        assert_eq!(routes(&arena), before);
    }

    #[test]
    fn source_reorder_cancels_before_work() {
        cancel_and_check(false, false, 1);
    }

    #[test]
    fn source_reorder_cancels_during_duplicate_scan() {
        cancel_and_check(false, false, 5);
    }

    #[test]
    fn source_reorder_commits_successful_swap() {
        for reverse in [false, true] {
            let (mut arena, view) = fixture(reverse, true);
            let mut expected = routes(&arena);
            if reverse {
                expected[1].points.reverse();
                expected[2].points.reverse();
            }
            expected.swap(1, 2);
            arena
                .reorder_source_duplicates(view, Cancellation::None)
                .unwrap();
            assert_eq!(routes(&arena), expected);
        }
    }

    #[test]
    fn source_reorder_rolls_back_cancellation_after_swap() {
        cancel_and_check(false, true, first_poll_after_swap(false));
    }

    #[test]
    fn source_reorder_rolls_back_panic_after_swap() {
        for reverse in [false, true] {
            let (mut arena, view) = fixture(reverse, true);
            let panic_at = first_poll_after_swap(reverse);
            let before = routes(&arena);
            let polls = Cell::new(0);
            let panic_if_swapped = || {
                polls.set(polls.get() + 1);
                if polls.get() == panic_at {
                    panic_any(0x5A_77u32);
                }
                None
            };
            let result = catch_unwind(AssertUnwindSafe(|| {
                arena.reorder_source_duplicates(view, Cancellation::Poll(&panic_if_swapped))
            }));
            assert_eq!(result.unwrap_err().downcast_ref::<u32>(), Some(&0x5A_77));
            assert_eq!(routes(&arena), before);
        }
    }
}
