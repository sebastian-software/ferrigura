// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/route_search_index_test.go.

use super::*;
use crate::{go_rand::GoRand, layout_graph::source_views::route_stage::tree_lane::TreeVisibility};

#[test]
fn source_route_search_index_matches_original_maps() {
    let mut rng = GoRand::new(17);
    let mut receipts = include_str!("../index-receipts.txt").lines();
    let trace = std::env::var_os("TALA_SOURCE_ROUTE_SEARCH_INDEX_TRACE").is_some();
    for trial in 0..100 {
        let digest = replay(&mut rng);
        let result = format!("{trial} {digest:016x}");
        if trace {
            println!("TALA_SOURCE_ROUTE_SEARCH_INDEX {result}");
        }
        assert_eq!(Some(result.as_str()), receipts.next());
    }
    assert!(receipts.next().is_none());
}

fn coordinate(rng: &mut GoRand) -> f64 {
    match rng.int31n(8) {
        0 => -0.0,
        1 => 0.0,
        _ => (rng.int31n(6) * 10) as f64,
    }
}

fn graph(rng: &mut GoRand) -> SourceOvg {
    let mut ovg = SourceOvg::new(Vec::new());
    for _ in 0..5 + rng.int31n(30) {
        let point = Point {
            x: coordinate(rng),
            y: coordinate(rng),
        };
        if rng.int31n(5) == 0 || ovg.vertex_at(point).is_none() {
            ovg.insert_vertex(point);
        }
    }
    for (index, &slot) in ovg.active.iter().enumerate() {
        ovg.states[slot].index = index;
    }
    let count = ovg.active.len();
    for _ in 0..2 * count {
        let from = ovg.active[rng.int31n(count)];
        let to = ovg.active[rng.int31n(count)];
        let a = ovg.vertices[from].point;
        let b = ovg.vertices[to].point;
        ovg.connect_charged(
            from,
            to,
            super::super::super::ovg::source_ovg_distance(a, b),
        );
    }
    ovg
}

fn replay(rng: &mut GoRand) -> u64 {
    let ovg = graph(rng);
    let first = &ovg.edges[0];
    let foreign = SourceOvgEdge {
        ends: [ovg.active[0], *ovg.active.last().unwrap()],
        distance: 0.0,
    };
    let impostor = SourceOvgEdge {
        ends: first.ends,
        distance: 0.0,
    };
    let stray = Vertex {
        point: Point {
            x: coordinate(rng),
            y: coordinate(rng),
        },
        owners: Vec::new(),
    };
    let links: Vec<_> = ovg
        .edges
        .iter()
        .enumerate()
        .chain([(0, &foreign), (0, &impostor)])
        .collect();
    let mut index = RouteSearchIndex::new(&ovg, Arc::new(PointClasses::new(&ovg)));
    assert_eq!(index.link_slot(first, 0), Some(0));
    assert!(index.link_slot(&impostor, 0).is_none());
    let mut witness = Witness::new(&ovg, &stray, &links);
    let mut points: Vec<(Point, Vec<usize>)> = Vec::new();
    let mut reference: Vec<_> = std::iter::repeat_with(LinkState::default)
        .take(links.len())
        .collect();
    for route in 0..200 {
        let operation = rng.int31n(4);
        if operation == 0 {
            let mut point = ovg.point(ovg.active[rng.int31n(ovg.active.len())]);
            if rng.int31n(4) == 0 {
                point = Point {
                    x: coordinate(rng) + 5.0,
                    y: coordinate(rng),
                };
            }
            index.add_route_at_point(point, route);
            if let Some((_, members)) = points.iter_mut().find(|(p, _)| *p == point) {
                members.push(route);
            } else {
                points.push((point, vec![route]));
            }
        } else {
            let slot = rng.int31n(links.len());
            let (hint, edge) = links[slot];
            let state = &mut reference[slot];
            match operation {
                1 => {
                    index.mark_nearby(edge, hint);
                    state.nearby = true;
                }
                2 => {
                    index.add_overlapping_route(edge, hint, route);
                    state.overlaps.push(route);
                }
                _ => {
                    index.mark_crossed(edge, hint);
                    state.crossed = true;
                }
            }
        }
    }

    let at_point = |point| {
        points
            .iter()
            .find(|(p, _)| *p == point)
            .map_or(&[][..], |(_, routes)| routes.as_slice())
    };
    let nodes = ovg
        .active
        .iter()
        .enumerate()
        .map(|(hint, &slot)| (hint, &ovg.vertices[slot]))
        .chain([(0, &stray)]);
    for (hint, node) in nodes {
        let actual = index.routes_at_node(node, hint);
        assert_eq!(actual, at_point(node.point));
        witness.membership(actual);
    }
    for _ in 0..50 {
        let point = Point {
            x: coordinate(rng) + (rng.int31n(2) * 5) as f64,
            y: coordinate(rng),
        };
        witness.point(point);
        let actual = index.routes_at_point(point);
        assert_eq!(actual, at_point(point));
        witness.membership(actual);
    }
    let has_routes = !index.class_routes.is_empty() || !index.detached_points.is_empty();
    assert_eq!(has_routes, !points.is_empty());
    witness.add([u64::from(has_routes)]);

    for ((hint, edge), expected) in links.into_iter().zip(&reference) {
        let nearby = index.is_nearby(edge, hint);
        let crossed = index.is_crossed(edge, hint);
        let overlaps = index.overlapping_routes(edge, hint);
        assert_eq!(
            (nearby, crossed, overlaps),
            (
                expected.nearby,
                expected.crossed,
                expected.overlaps.as_slice()
            )
        );
        witness.add([u64::from(nearby), u64::from(crossed)]);
        witness.membership(overlaps);
    }
    let crossed = index
        .links
        .iter()
        .chain(index.detached_links.values())
        .filter(|state| state.crossed)
        .count();
    assert_eq!(
        crossed,
        reference.iter().filter(|state| state.crossed).count()
    );
    witness.add([crossed as u64]);
    witness.0
}

struct Witness(u64);

impl Witness {
    fn new(ovg: &SourceOvg, stray: &Vertex, links: &[(usize, &SourceOvgEdge)]) -> Self {
        let mut witness = Self(0xcbf2_9ce4_8422_2325);
        witness.add([
            ovg.active.len() as u64,
            ovg.edges.len() as u64,
            links.len() as u64,
        ]);
        for &slot in &ovg.active {
            witness.point(ovg.vertices[slot].point);
        }
        witness.point(stray.point);
        for &(hint, edge) in links {
            let [from, to] = edge.ends.map(|slot| ovg.states[slot].index as u64);
            witness.add([from, to, hint as u64]);
        }
        witness
    }

    fn add(&mut self, words: impl IntoIterator<Item = u64>) {
        for word in words {
            self.0 = (self.0 ^ word).wrapping_mul(0x100_0000_01b3);
        }
    }

    fn point(&mut self, point: Point) {
        self.add([point.x.to_bits(), point.y.to_bits()]);
    }

    fn membership(&mut self, routes: &[usize]) {
        self.add([routes.len() as u64]);
        self.add(routes.iter().map(|&route| route as u64));
    }
}
