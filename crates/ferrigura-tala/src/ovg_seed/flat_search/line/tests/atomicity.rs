// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{routing_cancellation,straight_fallback_atomicity}_test.go.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};

use super::*;
use crate::limits::CancelReason;

const BUDGET: usize = 100_000;

struct FallbackFixture {
    nodes: Vec<NodeGeometry>,
    edges: Vec<OrdinaryEdge>,
    graph: crate::ovg_seed::LinkedVisibility,
    labels: Vec<Option<Rectangle>>,
    paths: Vec<Vec<Point>>,
}

impl FallbackFixture {
    fn new(edges: usize, already_straight: bool) -> Self {
        let mut nodes = Vec::new();
        let mut inventory = Vec::new();
        let mut pairs = Vec::new();
        let mut paths = Vec::new();
        for index in 0..edges {
            let y = f64::from(u32::try_from(index).unwrap()) * 300.0;
            nodes.extend([node(0.0, y, 40.0, 40.0), node(200.0, y, 40.0, 40.0)]);
            let pair = [index * 2, index * 2 + 1];
            pairs.push(pair);
            inventory.push(edge(pair, false));
            let mut path = Vec::with_capacity(8);
            path.push(Point {
                x: 40.0,
                y: y + 20.0,
            });
            if !already_straight {
                path.extend([
                    Point {
                        x: 40.0,
                        y: y + 100.0,
                    },
                    Point {
                        x: 200.0,
                        y: y + 100.0,
                    },
                ]);
            }
            path.push(Point {
                x: 200.0,
                y: y + 20.0,
            });
            paths.push(path);
        }
        let graph = rectangular_linked_visibility(&nodes, &pairs).unwrap();
        let labels = vec![None; nodes.len()];
        Self {
            nodes,
            edges: inventory,
            graph,
            labels,
            paths,
        }
    }

    fn search(&self) -> FlatSearch<'_> {
        let pairs = self
            .edges
            .iter()
            .map(|edge| edge.owners)
            .collect::<Vec<_>>();
        let weights = Weights::from_graph(&self.nodes, &pairs).unwrap();
        FlatSearch::new(&self.graph, &self.nodes, &self.labels, weights).unwrap()
    }

    fn routes(&self) -> Vec<Vec<Point>> {
        self.paths
            .iter()
            .map(|original| {
                let mut path = Vec::with_capacity(original.capacity());
                path.extend_from_slice(original);
                path
            })
            .collect()
    }
}

fn allocations(paths: &[Vec<Point>]) -> Vec<(*const Point, usize)> {
    paths
        .iter()
        .map(|path| (path.as_ptr(), path.capacity()))
        .collect()
}

fn cancel_fallback(fixture: &FallbackFixture, at: usize, used: usize) {
    let mut paths = fixture.routes();
    let original_allocations = allocations(&paths);
    let search = fixture.search();
    let weights = search.weights;
    let mut work = BUDGET;
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == at).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        search.straight_edges_fallback_with_cancellation(
            &fixture.edges,
            &mut paths,
            &mut work,
            Cancellation::Poll(&cancel),
        ),
        Err(Error::Cancelled),
    );
    assert_eq!(polls.get(), at);
    assert_eq!(BUDGET - work, used);
    assert_eq!(paths, fixture.paths);
    assert_eq!(allocations(&paths), original_allocations);
    assert_eq!(search.weights, weights);
}

#[test]
fn straight_fallback_cancels_before_the_first_edge_scan() {
    cancel_fallback(&FallbackFixture::new(1, true), 1, 0);
}

#[test]
fn straight_fallback_keeps_routes_when_cancelled_after_one_or_two_replacements() {
    // On the pinned scope the first replacement is visible to Go's poll 63
    // (one edge) or 194 (two edges). The second is visible on final poll 344.
    for (edges, poll, used) in [(1, 63, 61), (2, 194, 196), (2, 344, 346)] {
        cancel_fallback(&FallbackFixture::new(edges, false), poll, used);
    }
}

#[test]
fn straight_fallback_keeps_weights_and_routes_at_cost_and_final_polls() {
    // Go first initializes the cost cache in the bent path case before poll
    // 20. Rust reads positioned weights and owns no speculative cache.
    cancel_fallback(&FallbackFixture::new(1, false), 20, 19);
    // The source's named case stops on poll 31. Probe the actual full
    // operation's final poll on the same already-straight route as well.
    let straight = FallbackFixture::new(1, true);
    cancel_fallback(&straight, 31, 30);
    cancel_fallback(&straight, 61, 59);
}

#[test]
fn straight_fallback_propagates_panics_without_publishing_replacements() {
    #[derive(Debug, PartialEq)]
    struct Probe(usize);

    for (edges, at) in [(1, 63), (2, 194), (2, 344)] {
        let fixture = FallbackFixture::new(edges, false);
        let mut paths = fixture.routes();
        let original_allocations = allocations(&paths);
        let search = fixture.search();
        let weights = search.weights;
        let polls = Cell::new(0);
        let probe = || {
            polls.set(polls.get() + 1);
            if polls.get() == at {
                panic_any(Probe(at));
            }
            None
        };
        let mut work = BUDGET;
        let result = catch_unwind(AssertUnwindSafe(|| {
            search.straight_edges_fallback_with_cancellation(
                &fixture.edges,
                &mut paths,
                &mut work,
                Cancellation::Poll(&probe),
            )
        }));
        assert_eq!(result.unwrap_err().downcast_ref(), Some(&Probe(at)));
        assert_eq!(paths, fixture.paths);
        assert_eq!(allocations(&paths), original_allocations);
        assert_eq!(search.weights, weights);
    }
}

#[test]
fn route_line_cancels_at_the_pinned_entry_and_pair_preparation_polls() {
    let fixture = FallbackFixture::new(1, true);
    let search = fixture.search();
    let existing = [ExistingLine {
        edge: &fixture.edges[0],
        points: &[],
    }];
    for (at, used) in [(1, 0), (5, 4)] {
        let polls = Cell::new(0);
        let check = || {
            polls.set(polls.get() + 1);
            (polls.get() == at).then_some(CancelReason::Cancelled)
        };
        let mut work = BUDGET;
        let mut guard =
            GuardedScan::new(&mut work, Cancellation::Poll(&check)).with_poll_every_step();
        let result = guard.check().and_then(|()| {
            search.straight_line_guarded(&fixture.edges[0], &existing, Some(0), &mut guard)
        });
        assert_eq!(result, Err(Error::Cancelled));
        assert_eq!(polls.get(), at);
        assert_eq!(BUDGET - work, used);
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct OracleTrace {
    name: String,
    polls: usize,
    work: usize,
    costs_changed_at: usize,
    replacements: Vec<usize>,
    paths: Vec<Vec<Point>>,
    line_cost: f64,
}

#[test]
fn completed_straight_fallback_matches_pinned_go() {
    let fixtures = [
        ("line", 53, 52, 12, vec![0]),
        ("straight", 61, 59, 18, vec![0]),
        ("one", 63, 61, 20, vec![63]),
        ("two", 344, 346, 47, vec![194, 344]),
    ];
    let traces = std::env::var_os("TALA_TEST_STRAIGHT_FALLBACK").map(|path| {
        serde_json::from_slice::<Vec<OracleTrace>>(&std::fs::read(path).unwrap()).unwrap()
    });
    if let Some(traces) = &traces {
        assert_eq!(traces.len(), fixtures.len());
    }
    for (index, (name, expected_polls, expected_work, costs_changed_at, replacements)) in
        fixtures.into_iter().enumerate()
    {
        let fixture = FallbackFixture::new(if name == "two" { 2 } else { 1 }, name == "straight");
        let search = fixture.search();
        let mut paths = fixture.routes();
        let original_allocations = allocations(&paths);
        let mut work = BUDGET;
        let polls = Cell::new(0);
        let check = || {
            polls.set(polls.get() + 1);
            None
        };
        let cancellation = Cancellation::Poll(&check);
        let line_cost = if name == "line" {
            let existing = [ExistingLine {
                edge: &fixture.edges[0],
                points: &[],
            }];
            let mut guard = GuardedScan::new(&mut work, cancellation).with_poll_every_step();
            guard.check().unwrap();
            let route = search
                .straight_line_guarded(&fixture.edges[0], &existing, Some(0), &mut guard)
                .unwrap()
                .unwrap();
            paths[0] = route.ports.to_vec();
            route.cost
        } else {
            search
                .straight_edges_fallback_with_cancellation(
                    &fixture.edges,
                    &mut paths,
                    &mut work,
                    cancellation,
                )
                .unwrap();
            0.0
        };
        assert_eq!(polls.get(), expected_polls, "{name}");
        assert_eq!(BUDGET - work, expected_work, "{name}");
        for (index, path) in paths.iter().enumerate() {
            let y = f64::from(u32::try_from(index).unwrap()) * 300.0 + 20.0;
            assert_eq!(path, &[Point { x: 40.0, y }, Point { x: 200.0, y }]);
        }
        if name == "straight" {
            assert_eq!(allocations(&paths), original_allocations);
        }
        if let Some(traces) = &traces {
            let reference = &traces[index];
            assert_eq!(name, reference.name);
            assert_eq!(polls.get(), reference.polls);
            assert_eq!(BUDGET - work, reference.work);
            assert_eq!(paths, reference.paths);
            assert_eq!(line_cost.to_bits(), reference.line_cost.to_bits());
            assert_eq!(costs_changed_at, reference.costs_changed_at);
            assert_eq!(replacements, reference.replacements);
        }
    }
}
