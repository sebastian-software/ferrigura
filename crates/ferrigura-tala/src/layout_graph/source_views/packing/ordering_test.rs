// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/candidate_order_test.go.

use std::fmt::Write;

use super::super::tests::arena;
use super::*;
use crate::{
    Point,
    go_rand::fixture_legacy::LegacyRand,
    labeling::{CaptionAlignment, CaptionPosition},
    layout_graph::Label,
    limits::{Cancellation, MAX_BIN_PACK_WORK_UNITS},
};

struct Tile {
    parent: Option<usize>,
    origin: Point,
    size: [f64; 2],
    label: Option<(Label, CaptionPosition)>,
    icon: bool,
    fixed: bool,
}

struct Link {
    endpoints: [usize; 2],
    minimum: [f64; 2],
    route: Vec<Point>,
}

fn author_tile(rand: &mut LegacyRand, parent: Option<usize>, origin: Point) -> Tile {
    use CaptionAlignment::{Far, Middle, Near};
    let size = std::array::from_fn(|_| (20 + 10 * rand.intn(10)) as f64);
    let label = (rand.intn(4) == 0).then(|| {
        let positions = [
            CaptionPosition::Top(Middle),
            CaptionPosition::Left(Middle),
            CaptionPosition::Bottom(Far),
            CaptionPosition::Inside(Middle, Near),
            CaptionPosition::Right(Near),
        ];
        let position = positions[rand.intn(positions.len() as u64) as usize];
        let label = Label {
            text: "l".into(),
            width: (10 + rand.intn(90)) as f64,
            height: (10 + rand.intn(20)) as f64,
        };
        (label, position)
    });
    Tile {
        parent,
        origin,
        size,
        label,
        icon: rand.intn(8) == 0,
        fixed: false,
    }
}

fn ordering_graph(seed: i64) -> (GraphArena, Option<usize>) {
    let mut random = LegacyRand::new(seed);
    let mut tiles = Vec::new();
    let mut links = Vec::new();
    let containers = random.intn(3) as usize;
    for _ in 0..containers {
        tiles.push(author_tile(&mut random, None, Point { x: 0., y: 0. }));
    }
    let components = 2 + random.intn(9);
    let routed = random.intn(3) == 0;
    for _ in 0..components {
        let parent = (containers != 0 && random.intn(3) != 0)
            .then(|| random.intn(containers as u64) as usize);
        let bx = (40 * random.intn(40)) as f64;
        let by = (40 * random.intn(30)) as f64;
        let size = 1 + random.intn(5) as usize;
        let first = tiles.len();
        for _ in 0..size {
            let origin = Point {
                x: bx + (40 * random.intn(6)) as f64,
                y: by + (40 * random.intn(4)) as f64,
            };
            tiles.push(author_tile(&mut random, parent, origin));
        }
        let center = |tile: &Tile| Point {
            x: tile.origin.x + tile.size[0] / 2.0,
            y: tile.origin.y + tile.size[1] / 2.0,
        };
        for index in first + 1..tiles.len() {
            let minimum = if random.intn(4) == 0 {
                std::array::from_fn(|_| (20 + random.intn(60)) as f64)
            } else {
                [0.0; 2]
            };
            let route = if routed {
                let source = center(&tiles[index - 1]);
                let target = center(&tiles[index]);
                vec![
                    source,
                    Point {
                        x: target.x,
                        y: source.y,
                    },
                    target,
                ]
            } else {
                Vec::new()
            };
            links.push(Link {
                endpoints: [index - 1, index],
                minimum,
                route,
            });
        }
        if random.intn(12) == 0 {
            tiles[first].fixed = true;
        }
    }
    for container in 0..containers {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for tile in tiles.iter().filter(|tile| tile.parent == Some(container)) {
            for (axis, point) in [tile.origin.x, tile.origin.y].into_iter().enumerate() {
                min[axis] = min[axis].min(point);
                max[axis] = max[axis].max(point + tile.size[axis]);
            }
        }
        if min[0].is_finite() {
            tiles[container].origin = Point {
                x: min[0] - 40.0,
                y: min[1] - 40.0,
            };
            tiles[container].size = std::array::from_fn(|axis| max[axis] - min[axis] + 80.);
        }
    }
    let root = (containers == 1
        && tiles.iter().filter(|tile| tile.parent.is_none()).count() == 1
        && random.intn(2) == 0)
        .then_some(0);
    let mut arena = arena(
        tiles.len(),
        &links.iter().map(|link| link.endpoints).collect::<Vec<_>>(),
    );
    let view = arena.root();
    arena.containers_mut(view).clear();
    for (slot, tile) in tiles.into_iter().enumerate() {
        let body = &mut arena.ordered_graph.nodes[slot];
        [body.width, body.height] = tile.size;
        body.parent = tile.parent;
        body.fixed_top_left = tile.fixed.then_some(tile.origin);
        if let Some((label, position)) = tile.label {
            body.label = Some(label);
            body.packing_decoration.label_position = Some(position);
        }
        if tile.icon {
            body.packing_decoration.icon_position =
                Some(CaptionPosition::Top(CaptionAlignment::Near));
        }
        arena.node_state[slot].top_left = Some(tile.origin);
        if let Some(parent) = tile.parent {
            arena.node_state[parent].is_container = true;
        }
        arena
            .containers_mut(view)
            .entry(tile.parent)
            .or_default()
            .push(slot);
    }
    for (index, link) in links.into_iter().enumerate() {
        let edge = &mut arena.ordered_graph.edges[index];
        [edge.min_width, edge.min_height] = link.minimum;
        arena.edge_routes.insert(index, link.route);
    }
    (arena, root)
}

fn fingerprint(arena: &GraphArena) -> String {
    let mut text = String::new();
    for (slot, body) in arena.ordered_graph.nodes.iter().enumerate() {
        let Some(origin) = arena.node_state[slot].top_left else {
            text.push_str("nil;");
            continue;
        };
        let [x, y, width, height] = [origin.x, origin.y, body.width, body.height].map(f64::to_bits);
        write!(text, "{x:x},{y:x},{width:x},{height:x};").unwrap();
    }
    for slot in 0..arena.ordered_graph.edges.len() {
        for p in &arena.edge_routes[&slot] {
            write!(text, "e{:x},{:x};", p.x.to_bits(), p.y.to_bits()).unwrap();
        }
    }
    text
}

fn fingerprint_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

fn pack(arena: &mut GraphArena, root: Option<usize>, ordered: bool) -> Result<(), Error> {
    let cancellation = Cancellation::Signal(&|| None);
    let mut work = WorkGuard::new(cancellation, "BinPack", MAX_BIN_PACK_WORK_UNITS).unwrap();
    arena.source_bin_pack_routed_atomic_with_order(
        arena.root(),
        root,
        cancellation,
        ordered,
        &mut work,
    )
}

#[test]
fn source_pack_candidate_ordering_matches_plain_loop() {
    let receipt =
        include_str!("../../../../../../tools/tala-pilot/fixtures/source-binpack-ordering.txt");
    assert_eq!(receipt.lines().count(), 1500);
    let mut moved = 0;
    for line in receipt.lines() {
        let fields = line.split_ascii_whitespace().collect::<Vec<_>>();
        let seed = fields[0].parse().unwrap();
        let [go_before, go_after] =
            [fields[1], fields[2]].map(|value| u64::from_str_radix(value, 16).unwrap());
        let go_error = fields[3].parse::<bool>().unwrap();
        let (mut ordered, root) = ordering_graph(seed);
        let (mut plain, _) = ordering_graph(seed);
        let before = fingerprint(&ordered);
        assert_eq!(
            fingerprint_hash(&before),
            go_before,
            "seed {seed}: original geometry"
        );
        let ordered_result = pack(&mut ordered, root, true);
        let plain_result = pack(&mut plain, root, false);
        assert_eq!(ordered_result, plain_result, "seed {seed}: ordered status");
        assert_eq!(ordered_result.is_err(), go_error, "seed {seed}: Go status");
        let ordered = fingerprint(&ordered);
        let plain = fingerprint(&plain);
        assert_eq!(ordered, plain, "seed {seed}: ordered geometry");
        assert_eq!(
            fingerprint_hash(&ordered),
            go_after,
            "seed {seed}: Go geometry"
        );
        moved += usize::from(plain != before || plain_result.is_err());
    }
    assert!(moved >= 300, "{moved} of 1500 drawings changed");
}
