// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length_inline_test.go.

use super::super::{NodeEdgeLengthScorer, NodeScoreOptions, ScoreBound};
use super::{Edge, EdgeCost, Graph, NodeGeometry, Point, Work, count_score, fixture};
use crate::go_rand::GoRand;
use crate::layout_graph::{HerdSide, leaf_clusters::Arrangement};
use crate::sizeless::HerdFence;
use crate::sizeless::sized_cost::clusters::ClusterLink;

// Each entry is the ordered node/edge count and cell size obtained independently
// from the original Go generator. Trial four is its one active cluster.
const TRIALS: [(usize, usize, f64); 30] = [
    (33, 69, 10.0),
    (22, 40, 10.0),
    (17, 29, 10.0),
    (32, 48, 10.0),
    (25, 41, 30.0),
    (21, 46, 30.0),
    (18, 33, 10.0),
    (26, 45, 10.0),
    (35, 66, 10.0),
    (22, 40, 30.0),
    (17, 33, 10.0),
    (33, 67, 10.0),
    (19, 32, 10.0),
    (23, 38, 30.0),
    (17, 30, 30.0),
    (22, 42, 30.0),
    (31, 60, 10.0),
    (25, 43, 30.0),
    (21, 40, 10.0),
    (32, 64, 10.0),
    (19, 38, 10.0),
    (32, 66, 10.0),
    (16, 24, 10.0),
    (28, 54, 10.0),
    (33, 62, 30.0),
    (16, 33, 10.0),
    (17, 30, 10.0),
    (35, 64, 10.0),
    (16, 32, 10.0),
    (29, 49, 10.0),
];

#[test]
fn bounded_node_score_preserves_discard_decisions_and_kept_scores() {
    let mut random = GoRand::new(17);
    let mut stopped = 0;
    let mut checks = 0;
    for (trial, (node_count, edge_count, cell_size)) in TRIALS.into_iter().enumerate() {
        let mut sample = RandomGraph::draw(&mut random);
        if trial % 3 == 1 {
            // AddClusters uses its own RNG, seeded by one draw from this stream.
            let _ = random.int63();
        }
        let routing = if trial == 4 {
            sample.capture_cluster()
        } else {
            Vec::new()
        };
        assert_eq!(
            (
                sample.bodies.len(),
                sample.graph.edges.len(),
                sample.cell_size
            ),
            (node_count, edge_count, cell_size)
        );
        let mut topology = sample.edge_cost(trial == 4);
        topology.set_clusters(&routing);
        if trial == 4 {
            // The source retains leaf 25's near reference to abducted member
            // 26. Supply its live geometry without adding a graph obstacle.
            sample.bodies.push(body(26, 100.0, 500.0, 60.0, 20.0));
            sample.parents.push(Some(CLUSTER_VESSEL));
        }
        warm(&topology, &sample.bodies);

        let options = NodeScoreOptions {
            enforce_gap: trial % 2 == 0,
            ..NodeScoreOptions::sized(true)
        };
        for middle in 0..node_count {
            let origin = [sample.bodies[middle].x, sample.bodies[middle].y];
            let mut sweep = NodeEdgeLengthScorer::sweep(&topology, middle, options);
            for step in 0..8 {
                sample.move_body(
                    middle,
                    [
                        origin[0] + 20.0 * (number(&mut random, 40) - 20.0),
                        origin[1] + 20.0 * (number(&mut random, 40) - 20.0),
                    ],
                );
                let mut direct = NodeEdgeLengthScorer::new(&topology, middle, options);
                let expected = direct
                    .score(&sample.bodies, &mut Work::new(u64::MAX), None)
                    .unwrap();
                let offset = number(&mut random, 300);
                let bounds = [
                    expected - offset,
                    expected - offset - 0.0001,
                    expected - offset + 0.0001,
                    expected - offset - 1.0,
                    expected - offset + 1.0,
                    expected / 2.0 - offset,
                    -offset,
                    f64::NEG_INFINITY,
                    f64::INFINITY,
                    f64::NAN,
                    number(&mut random, 5000),
                ];
                for maximum in bounds {
                    let bound = ScoreBound::new(offset, maximum);
                    let got = sweep
                        .score_unless_above(&sample.bodies, &mut Work::new(u64::MAX), None, bound)
                        .unwrap();
                    assert_eq!(
                        bound.discards(got),
                        bound.discards(expected),
                        "trial {trial}, node {middle}, step {step}, bound {maximum}, offset {offset}, scores {got} / {expected}"
                    );
                    if !bound.discards(expected) {
                        assert_eq!(got.to_bits(), expected.to_bits());
                    }
                    stopped += usize::from(got.to_bits() != expected.to_bits());
                    checks += 1;
                }
            }
            sample.move_body(middle, origin);
        }
    }
    assert_eq!(checks, 64_416);
    assert!(stopped > 0);
}

#[test]
fn bounded_node_score_evaluates_negative_common_uncle_cost_in_full() {
    let bodies = [
        body(1, 0.0, 0.0, 100.0, 100.0),
        body(2, -200.0, 10.0, 40.0, 50.0),
        body(3, 200.0, 10.0, 40.0, 50.0),
        body(4, -2000.0, 900.0, 40.0, 40.0),
    ];
    let graph = Graph {
        direction: None,
        nodes: Vec::new(),
        edges: vec![edge(0, &bodies[1], &bodies[3], false)],
    };
    let mut topology = EdgeCost::new(&graph, &bodies, 100.0, &[0, 1, 2, 3]).unwrap();
    topology.restore_full_turn_cost();
    topology.set_common_uncles(vec![vec![], vec![0, 1, 2], vec![], vec![]]);
    warm(&topology, &bodies);

    assert_eq!(topology.turn_cost(), 243.772_434_864_978_12);
    let uncle = topology
        .uncle_cost(1, &bodies, 100.0, &mut Work::new(u64::MAX))
        .unwrap();
    assert!(uncle < 0.0);
    let options = NodeScoreOptions::sized(true);
    let mut direct = NodeEdgeLengthScorer::new(&topology, 1, options);
    let expected = direct
        .score(&bodies, &mut Work::new(u64::MAX), None)
        .unwrap();
    assert_eq!(expected.to_bits(), 0x40a6_078b_7c95_26be);
    let mut sweep = NodeEdgeLengthScorer::sweep(&topology, 1, options);
    for maximum in [expected + 0.5, expected + 1000.0, expected - 0.5] {
        let got = sweep
            .score_unless_above(
                &bodies,
                &mut Work::new(u64::MAX),
                None,
                ScoreBound::new(0.0, maximum),
            )
            .unwrap();
        assert_eq!(got.to_bits(), expected.to_bits());
    }
}

#[test]
fn bounded_node_score_preserves_cold_and_observed_full_evaluations() {
    let (bodies, topology) = fixture(7, true, false);
    let options = NodeScoreOptions::sized(true);
    let mut sweep = NodeEdgeLengthScorer::sweep(&topology, 0, options);
    let limit = ScoreBound::new(0.0, f64::NEG_INFINITY);
    let mut work = Work::new(u64::MAX);
    assert_eq!(topology.cached_turn_cost(), 0.0);
    assert_eq!(
        sweep
            .score_unless_above(&bodies, &mut work, None, limit)
            .unwrap()
            .to_bits(),
        super::LABELED
    );
    assert_eq!(topology.cached_turn_cost(), 1.0);
    for (maximum, expected) in [
        (1.0, 90.0_f64.to_bits()),
        (95.0, 97.0_f64.to_bits()),
        (500.0, 575.0_f64.to_bits()),
        (f64::INFINITY, super::LABELED),
    ] {
        let bound = ScoreBound::new(0.0, maximum);
        let got = sweep
            .score_unless_above(&bodies, &mut work, None, bound)
            .unwrap();
        assert_eq!(got.to_bits(), expected);
    }

    let mut plain = NodeEdgeLengthScorer::new(&topology, 0, options);
    let (expected, polls) = count_score(&mut plain, &bodies, usize::MAX);
    let observed = std::cell::Cell::new(0);
    let check = || {
        observed.set(observed.get() + 1);
        Ok(())
    };
    let got = sweep
        .score_unless_above(&bodies, &mut work, Some(&check), limit)
        .map(f64::to_bits);
    assert_eq!(got, expected);
    assert_eq!(observed.get(), polls);
}

fn warm(topology: &EdgeCost, bodies: &[NodeGeometry]) {
    for node in 0..topology.adjacency.len() {
        topology
            .score(node, bodies, &mut Work::new(u64::MAX))
            .unwrap();
    }
    assert!(topology.cached_turn_cost() > 0.0);
}

struct RandomGraph {
    graph: Graph,
    bodies: Vec<NodeGeometry>,
    parents: Vec<Option<i64>>,
    cell_size: f64,
    nears: [i64; 2],
    herd: i64,
    sibling_set: [i64; 3],
}

const CLUSTER_VESSEL: i64 = 2_153_540_505_972_973_789;

impl RandomGraph {
    fn draw(random: &mut GoRand) -> Self {
        let mut parents = Vec::new();
        let mut bodies = Vec::new();
        for index in 0..4 {
            let (width, height) = (300.0 + number(random, 400), 200.0 + number(random, 300));
            let (x, y) = (
                20.0 * number(random, 100) - 1000.0,
                20.0 * number(random, 100) - 1000.0,
            );
            let parent = if random.int31n(2) == 0 && index != 0 {
                Some(i64::try_from(random.int31n(index)).unwrap() + 1)
            } else {
                None
            };
            bodies.push(body(i64::try_from(index).unwrap() + 1, x, y, width, height));
            parents.push(parent);
        }
        let count = 12 + i64::try_from(random.int31n(20)).unwrap();
        for index in 0..count {
            let (mut width, height) = (
                20.0 + 20.0 * number(random, 3),
                20.0 + 20.0 * number(random, 2),
            );
            if random.int31n(15) == 0 {
                width = -width;
            }
            let (x, y) = (
                20.0 * number(random, 60) - 600.0,
                20.0 * number(random, 60) - 600.0,
            );
            let parent =
                (random.int31n(3) == 0).then(|| i64::try_from(random.int31n(4)).unwrap() + 1);
            bodies.push(body(index + 5, x, y, width, height));
            parents.push(parent);
        }
        let mut edges = Vec::new();
        for (from, source) in bodies.iter().enumerate() {
            let mut slot = 0;
            while slot < 1 + random.int31n(3) {
                let target = random.int31n(bodies.len());
                if target != from {
                    edges.push(edge(
                        edges.len(),
                        source,
                        &bodies[target],
                        random.int31n(4) == 0,
                    ));
                }
                slot += 1;
            }
        }
        let shortest = bodies
            .iter()
            .map(|body| body.width.min(body.height))
            .fold(f64::INFINITY, f64::min);
        let cell_size = (3.0 * shortest / 2.0).ceil().max(10.0);
        Self {
            graph: Graph {
                direction: None,
                nodes: Vec::new(),
                edges,
            },
            bodies,
            parents,
            cell_size,
            nears: [count + 4, count + 3],
            herd: count + 2,
            sibling_set: [count + 1, count, count - 1],
        }
    }

    fn id(&self, slot: usize) -> i64 {
        self.bodies[slot].id.parse().unwrap()
    }

    fn slot(&self, id: i64) -> Option<usize> {
        let id = id.to_string();
        self.bodies.iter().position(|body| body.id == id)
    }

    fn capture_cluster(&mut self) -> Vec<Option<ClusterLink>> {
        // Go's AddClusters merges leaves 5 and 26 into this column. Keep its
        // live offsets and the two abducted edges in the original edge order.
        let vessel = body(CLUSTER_VESSEL, 100.0, -260.0, 60.0, 60.0);
        for member in [26, 5] {
            let slot = self.slot(member).unwrap();
            self.bodies.remove(slot);
            self.parents.remove(slot);
        }
        let vessel_slot = self.bodies.len();
        self.bodies.push(vessel.clone());
        self.parents.push(None);
        self.graph
            .edges
            .iter_mut()
            .map(|edge| {
                let (member, x, y) = match edge.source.as_str() {
                    "5" => (5, 300.0, 0.0),
                    "26" => (26, 0.0, 760.0),
                    _ => return None,
                };
                assert_eq!(edge.target, "19");
                edge.source.clone_from(&vessel.id);
                Some(ClusterLink {
                    member,
                    vessel: vessel_slot,
                    arrangement: Arrangement::Column,
                    member_offset: Point { x, y },
                    member_width: 60.0,
                    member_height: 20.0,
                    other_external: None,
                })
            })
            .collect()
    }

    fn edge_cost(&self, clustered: bool) -> EdgeCost {
        let order: Vec<_> = (0..self.bodies.len()).collect();
        let mut cost = EdgeCost::new(&self.graph, &self.bodies, self.cell_size, &order).unwrap();
        let ids = order.iter().map(|&slot| self.id(slot)).collect::<Vec<_>>();
        let parents = self
            .parents
            .iter()
            .map(|parent| parent.and_then(|id| self.slot(id)))
            .collect::<Vec<_>>();
        cost.set_positioned_compound(&ids, &parents, &order, Vec::new())
            .unwrap();
        let mut nears = vec![Vec::new(); order.len()];
        if let (Some(first), Some(second)) = (self.slot(self.nears[0]), self.slot(self.nears[1])) {
            nears[first].push(second);
            nears[second].push(first);
        } else if clustered {
            assert_eq!(self.nears, [26, 25]);
            nears[self.slot(25).unwrap()].push(self.bodies.len());
        }
        let mut herds = vec![None; order.len()];
        if let Some(slot) = self.slot(self.herd) {
            herds[slot] = Some(HerdFence {
                side: HerdSide::Left,
                coordinate: -50.0,
            });
        }
        cost.set_global_proximity(nears, herds);
        let mut siblings = vec![Vec::new(); order.len()];
        let group = self.sibling_set.map(|id| self.slot(id).unwrap());
        siblings[group[0]].extend(group);
        cost.set_common_uncles(siblings);
        cost.restore_full_turn_cost();
        cost
    }

    fn move_body(&mut self, node: usize, [x, y]: [f64; 2]) {
        let id = self.id(node);
        let (dx, dy) = (x - self.bodies[node].x, y - self.bodies[node].y);
        for index in 0..self.bodies.len() {
            let mut at = Some(self.id(index));
            while let Some(parent) = at {
                if parent == id {
                    self.bodies[index].x += dx;
                    self.bodies[index].y += dy;
                    break;
                }
                at = self.slot(parent).and_then(|slot| self.parents[slot]);
            }
        }
    }
}

fn number(random: &mut GoRand, limit: usize) -> f64 {
    f64::from(u32::try_from(random.int31n(limit)).unwrap())
}

fn body(id: i64, x: f64, y: f64, width: f64, height: f64) -> NodeGeometry {
    NodeGeometry {
        id: id.to_string(),
        x,
        y,
        width,
        height,
    }
}

fn edge(id: usize, from: &NodeGeometry, to: &NodeGeometry, labeled: bool) -> Edge {
    Edge {
        id: id.to_string(),
        source: from.id.clone(),
        target: to.id.clone(),
        source_arrow: false,
        target_arrow: false,
        label: if labeled {
            "label".into()
        } else {
            String::new()
        },
        label_width: if labeled { 20.0 } else { 0.0 },
        label_height: if labeled { 8.0 } else { 0.0 },
    }
}
