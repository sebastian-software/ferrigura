// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::fast_hash::FastHashSet;
use crate::layout_graph::source_trees::source_fixture;
use crate::limits::{CancelReason, Cancellation};
use crate::ovg_seed::search::RouteSearchWork;

impl RouteEntry for Option<SourceRoute> {
    fn route(&self) -> Option<&SourceRoute> {
        self.as_ref()
    }

    fn route_mut(&mut self) -> &mut SourceRoute {
        self.as_mut().expect("validated selected route")
    }
}

impl SelectedRouteWork for RouteSearchWork<'_> {
    fn bind(&mut self) -> Result<(), Error> {
        self.check()
    }

    fn finish(&mut self) -> Result<(), Error> {
        self.check()
    }
}

#[derive(Deserialize)]
struct Fixture {
    bodies: Vec<(Option<Point>, [f64; 2])>,
    edges: Vec<FixtureEdge>,
    active_edges: Vec<usize>,
    routes: Vec<Option<FixtureRoute>>,
    selected: Option<FastHashSet<usize>>,
    reorder: bool,
    limit: u64,
    poll: Option<u64>,
}

#[derive(Deserialize)]
struct FixtureEdge {
    ends: [usize; 2],
    columns: [Option<usize>; 2],
    invalid_from: bool,
}

#[derive(Deserialize, Serialize)]
struct FixtureRoute {
    edge: usize,
    points: Vec<Point>,
    ports: [Point; 2],
}

impl From<FixtureRoute> for SourceRoute {
    fn from(route: FixtureRoute) -> Self {
        Self {
            edge: route.edge,
            points: route.points,
            ports: route.ports,
        }
    }
}

impl From<SourceRoute> for FixtureRoute {
    fn from(route: SourceRoute) -> Self {
        Self {
            edge: route.edge,
            points: route.points,
            ports: route.ports,
        }
    }
}

fn initial_route(edge: usize) -> Vec<Point> {
    vec![
        Point {
            x: edge as f64,
            y: -10.0,
        },
        Point {
            x: edge as f64,
            y: -20.0,
        },
    ]
}

impl Fixture {
    fn arena(&self) -> GraphArena {
        let mut nodes = Vec::<Value>::new();
        for (slot, (point, [width, height])) in self.bodies.iter().enumerate() {
            nodes.push(json!({
                "id": slot + 1, "topLeft": point, "width": width, "height": height, "fixed": false,
                "isContainer": false, "table": false, "forceHierarchy": false,
                "active": true, "ownsGraph": true, "nears": []
            }));
        }
        let mut edges = Vec::<Value>::new();
        for (slot, edge) in self.edges.iter().enumerate() {
            edges.push(json!({
                "id": slot + 1, "from": edge.ends[0] + 1, "to": edge.ends[1] + 1,
                "arrows": ["", ""]
            }));
        }
        let input = serde_json::from_value(json!({
            "nodes": nodes, "edges": edges, "containers": [], "sequences": [],
            "rootHierarchy": false, "extractOnly": false
        }))
        .unwrap();
        let mut arena = source_fixture(&input).unwrap();
        let view = arena.root();
        arena.view_mut(view).edges.clone_from(&self.active_edges);
        for (slot, edge) in self.edges.iter().enumerate() {
            arena.edge_columns.insert(slot, edge.columns);
            if edge.invalid_from {
                arena.ordered_graph.edges[slot].from = usize::MAX;
            }
            arena.edge_routes.insert(slot, initial_route(slot));
        }
        arena
    }

    fn observe(mut self) -> Result<Observation, Error> {
        let mut arena = self.arena();
        let root = arena.root();
        let polls = Cell::new(0_u64);
        let check = || {
            let count = polls.get() + 1;
            polls.set(count);
            (count >= self.poll.unwrap()).then_some(CancelReason::Cancelled)
        };
        let cancellation = if self.poll.is_some() {
            Cancellation::Poll(&check)
        } else {
            Cancellation::None
        };
        let mut work = RouteSearchWork::new(self.limit, cancellation)?;
        let mut routes: Vec<Option<SourceRoute>> = self
            .routes
            .drain(..)
            .map(|route| route.map(Into::into))
            .collect();
        let result = if routes.iter().any(Option::is_none) {
            prepare_route_entries(
                &arena,
                root,
                &mut routes,
                self.selected.as_ref(),
                &mut work,
                self.reorder,
            )
        } else {
            let mut valid: Vec<_> = routes.drain(..).flatten().collect();
            let result = prepare_selected_routes(
                &arena,
                root,
                &mut valid,
                self.selected.as_ref(),
                &mut work,
                self.reorder,
            );
            routes = valid.into_iter().map(Some).collect();
            result
        };
        let mut projected = Vec::new();
        let status =
            match result {
                Ok(updates) => {
                    projected.extend(updates.iter().map(|update| {
                        (update.edge, update.points.clone(), update.points.capacity())
                    }));
                    apply_route_updates(&mut arena, updates);
                    "ok"
                }
                Err(Error::WorkLimit) => "workLimit",
                Err(Error::Cancelled) => "cancelled",
                Err(Error::InvalidGraph) => "invalid",
                Err(error) => return Err(error),
            };
        let graph = (0..self.edges.len())
            .map(|edge| arena.edge_routes.remove(&edge).unwrap().into_points())
            .collect();
        Ok(Observation {
            status,
            projected,
            graph,
            routes: routes
                .into_iter()
                .map(|route| route.map(Into::into))
                .collect(),
            work: work.used(),
            polls: polls.get(),
        })
    }
}

#[derive(Serialize)]
struct Observation {
    status: &'static str,
    projected: Vec<(usize, Vec<Point>, usize)>,
    graph: Vec<Vec<Point>>,
    routes: Vec<Option<FixtureRoute>>,
    work: u64,
    polls: u64,
}

#[test]
#[ignore = "parity: needs TALA_SOURCE_SELECTED_ROUTES_INPUT from the pinned Go oracle"]
fn source_selected_routes_match_pinned_go() {
    let path = std::env::var_os("TALA_SOURCE_SELECTED_ROUTES_INPUT")
        .expect("set TALA_SOURCE_SELECTED_ROUTES_INPUT");
    let fixtures: Vec<Fixture> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    for fixture in fixtures {
        let observation = fixture.observe().unwrap();
        println!(
            "TALA_SOURCE_SELECTED_ROUTES {}",
            serde_json::to_string(&observation).unwrap()
        );
    }
}

fn atomic_fixture() -> Fixture {
    Fixture {
        bodies: vec![
            (Some(Point { x: 0.0, y: 0.0 }), [40.0, 40.0]),
            (Some(Point { x: 100.0, y: 100.0 }), [40.0, 40.0]),
        ],
        edges: vec![FixtureEdge {
            ends: [0, 1],
            columns: [None; 2],
            invalid_from: false,
        }],
        active_edges: vec![0],
        routes: vec![],
        selected: None,
        reorder: false,
        limit: 2,
        poll: None,
    }
}

fn atomic_route() -> SourceRoute {
    SourceRoute {
        edge: 0,
        points: [(0.0, 50.0), (25.0, 50.0), (75.0, 50.0), (100.0, 50.0)]
            .map(|(x, y)| Point { x, y })
            .to_vec(),
        ports: [Point { x: 25.0, y: 50.0 }, Point { x: 75.0, y: 50.0 }],
    }
}

fn assert_original_backing_unchanged(
    arena: &GraphArena,
    [first, second]: [Point; 2],
    original: (*const Point, usize),
) {
    let route = &arena.edge_routes[&0];
    assert_eq!(route.as_slice(), [first, second]);
    assert_eq!((route.as_ptr(), route.capacity()), original);
}

#[test]
fn source_finalization_work_limit_preserves_route_backing_and_points() {
    let mut arena = atomic_fixture().arena();
    let view = arena.root();
    let authored = [Point { x: 0.0, y: 50.0 }, Point { x: 100.0, y: 50.0 }];
    arena.edge_routes.insert(0, authored.to_vec());
    let route = &arena.edge_routes[&0];
    let original = (route.as_ptr(), route.capacity());
    let mut work = RouteSearchWork::new(2, Cancellation::None).unwrap();
    assert_eq!(
        prepare_selected_routes(&arena, view, &mut [atomic_route()], None, &mut work, false),
        Err(Error::WorkLimit)
    );
    assert_eq!(work.used(), 2);
    assert_original_backing_unchanged(&arena, authored, original);
}

#[test]
fn source_finalization_rejects_malformed_selected_sets_atomically() {
    let mut arena = atomic_fixture().arena();
    let view = arena.root();
    let authored = [Point { x: 0.0, y: 50.0 }, Point { x: 100.0, y: 50.0 }];
    arena.edge_routes.insert(0, authored.to_vec());
    let route = &arena.edge_routes[&0];
    let original = (route.as_ptr(), route.capacity());
    let selected = FastHashSet::from_iter([0]);
    for (mut routes, charged) in [
        (vec![None, Some(atomic_route())], 1),
        (vec![Some(atomic_route()), Some(atomic_route())], 2),
        (vec![], 0),
    ] {
        let mut work = RouteSearchWork::new(120_000_000, Cancellation::None).unwrap();
        assert_eq!(
            prepare_route_entries(&arena, view, &mut routes, Some(&selected), &mut work, false),
            Err(Error::InvalidGraph)
        );
        assert_eq!(work.used(), charged);
        assert_original_backing_unchanged(&arena, authored, original);
    }
}
