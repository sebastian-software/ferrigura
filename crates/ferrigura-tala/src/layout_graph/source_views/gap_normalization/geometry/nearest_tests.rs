// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/gap_noop_replay_test.go.

use super::*;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::tests::arena;

fn choose_leaf(random: &mut GoRand) -> usize {
    3 + random.int31n(45)
}

fn seeded_graph(random: &mut GoRand) -> GraphArena {
    let frames: [_; 3] = std::array::from_fn(|_| Point {
        x: (500 * random.int31n(4)) as f64,
        y: 0.,
    });
    let leaves: [_; 45] = std::array::from_fn(|_| {
        let point = Point {
            x: (50 * random.int31n(8)) as f64,
            y: (50 * random.int31n(8)) as f64,
        };
        let parent = random.int31n(4);
        (point, (parent < frames.len()).then_some(parent))
    });
    let edges = (0..60)
        .filter_map(|_| {
            let from = choose_leaf(random);
            let to = choose_leaf(random);
            (from != to).then_some([from, to])
        })
        .collect::<Vec<_>>();
    let mut graph = arena(frames.len() + leaves.len(), &edges);
    let view = graph.root();
    // Go uses AddNodeUnchecked for the frames and the unparented leaves.
    graph.containers_mut(view).clear();
    for (slot, point) in frames.into_iter().enumerate() {
        graph.node_state[slot].top_left = Some(point);
        let node = &mut graph.ordered_graph.nodes[slot];
        node.width = 400.;
        node.height = 400.;
    }
    for (index, (point, parent)) in leaves.into_iter().enumerate() {
        let slot = index + frames.len();
        let node = &mut graph.ordered_graph.nodes[slot];
        node.width = 20.;
        node.height = 20.;
        node.parent = parent;
        graph.node_state[slot].top_left = Some(point);
        if let Some(parent) = parent {
            graph.node_state[parent].is_container = true;
            graph
                .containers_mut(view)
                .entry(Some(parent))
                .or_default()
                .push(slot);
        }
    }
    for edge in &mut graph.ordered_graph.edges {
        edge.target_arrow = false;
    }
    graph
}

#[derive(Clone, Copy)]
struct Query {
    behind: usize,
    ahead: usize,
    shared: Option<usize>,
    horizontal: bool,
    forwards: bool,
}

impl Query {
    fn key(self, bounds: Box) -> f64 {
        match (self.horizontal, self.forwards) {
            (true, true) => bounds.x,
            (true, false) => bounds.right(),
            (false, true) => bounds.y,
            (false, false) => bounds.bottom(),
        }
    }

    fn ordered_best(self, graph: &GraphArena, connected: &[usize]) -> (Option<usize>, usize) {
        let behind = body(graph, self.behind).unwrap();
        let ahead = body(graph, self.ahead).unwrap();
        let origin = Point {
            x: behind.x,
            y: behind.y,
        };
        let (leading, trailing) = if self.forwards {
            (behind, ahead)
        } else {
            (ahead, behind)
        };
        let mut best = None;
        let mut ties = 0;
        for &node in connected {
            if node == self.behind
                || node == self.ahead
                || graph.ordered_graph.nodes[node].parent != self.shared
            {
                continue;
            }
            let bounds = body(graph, node).unwrap();
            let delta = graph
                .node_gap_counted(self.behind, node, origin, &mut 0)
                .unwrap() as f64;
            let between = if self.horizontal {
                bounds.bottom() >= behind.y - delta
                    && bounds.y <= behind.bottom() + delta
                    && bounds.right() >= leading.right()
                    && bounds.x <= trailing.x
            } else {
                bounds.right() >= behind.x - delta
                    && bounds.x <= behind.right() + delta
                    && bounds.bottom() >= leading.bottom()
                    && bounds.y <= trailing.y
            };
            if !between {
                continue;
            }
            let key = self.key(bounds);
            if best.is_none_or(|(_, previous)| {
                if self.forwards {
                    key < previous
                } else {
                    key > previous
                }
            }) {
                best = Some((node, key));
                ties = 1;
            } else if best.is_some_and(|(_, previous)| key == previous) {
                ties += 1;
            }
        }
        (best.map(|(node, _)| node), ties)
    }

    fn actual(self, graph: &GraphArena, excluded: &[usize]) -> Option<usize> {
        let reduction = GapReduction {
            axis: if self.horizontal {
                CompactionAxis::Horizontal
            } else {
                CompactionAxis::Vertical
            },
            direction: if self.forwards {
                GapDirection::Forward
            } else {
                GapDirection::Backward
            },
            recover_symmetry: false,
        };
        reduction
            .nearest_between(graph, graph.root(), self.behind, self.ahead, excluded)
            .unwrap()
    }
}

struct Witness {
    digest: u64,
    cases: usize,
    hits: usize,
    ties: usize,
}

impl Witness {
    fn add(&mut self, words: impl IntoIterator<Item = u64>) {
        self.digest = words.into_iter().fold(self.digest, |digest, word| {
            (digest ^ word).wrapping_mul(1_099_511_628_211)
        });
    }

    fn new(graph: &GraphArena) -> Self {
        let mut witness = Self {
            digest: 0xcbf2_9ce4_8422_2325,
            cases: 0,
            hits: 0,
            ties: 0,
        };
        let nodes = &graph.view(graph.root()).nodes;
        witness.add([nodes.len() as u64]);
        for &node in nodes {
            let bounds = body(graph, node).unwrap();
            witness.add([
                id(graph, Some(node)),
                id(graph, graph.owning_container(node)),
                bounds.x.to_bits(),
                bounds.y.to_bits(),
                bounds.width.to_bits(),
                bounds.height.to_bits(),
            ]);
        }
        let edges = &graph.view(graph.root()).edges;
        witness.add([edges.len() as u64]);
        for &edge in edges {
            let edge = &graph.ordered_graph.edges[edge];
            witness.add([id(graph, Some(edge.from)), id(graph, Some(edge.to))]);
        }
        witness
    }

    fn record(
        &mut self,
        graph: &GraphArena,
        query: Query,
        excluded: &[usize],
        order: &[usize],
        hit: Option<usize>,
        ties: usize,
    ) {
        self.cases += 1;
        self.hits += usize::from(hit.is_some());
        self.ties += usize::from(ties > 1);
        let flags = u64::from(query.horizontal) | (u64::from(query.forwards) << 1);
        self.add([
            id(graph, Some(query.behind)),
            id(graph, Some(query.ahead)),
            id(graph, query.shared),
            flags,
            excluded.len() as u64,
        ]);
        self.add(excluded.iter().map(|&node| id(graph, Some(node))));
        self.add([order.len() as u64]);
        self.add(order.iter().map(|&node| id(graph, Some(node))));
        self.add([id(graph, hit), ties as u64]);
    }
}

fn id(graph: &GraphArena, node: Option<usize>) -> u64 {
    node.map_or(0, |node| graph.ordered_graph.nodes[node].id as u64)
}

#[test]
fn source_nearest_between_matches_all_pinned_ordered_reachability_cases() {
    let mut receipts = Vec::new();
    for seed in 1..=40 {
        let mut random = GoRand::new(seed);
        let graph = seeded_graph(&mut random);
        let mut witness = Witness::new(&graph);
        for case in 0..30 {
            let behind = choose_leaf(&mut random);
            let ahead = choose_leaf(&mut random);
            if behind == ahead {
                continue;
            }
            let mut excluded = vec![behind];
            if random.int31n(3) == 0 {
                excluded.push(choose_leaf(&mut random));
            }
            let shared = graph.ordered_graph.nodes[behind]
                .parent
                .filter(|&owner| graph.ordered_graph.nodes[ahead].parent == Some(owner));
            let ordered = graph.source_connected_nodes(graph.root(), ahead, &excluded);
            for horizontal in [true, false] {
                for forwards in [true, false] {
                    let query = Query {
                        behind,
                        ahead,
                        shared,
                        horizontal,
                        forwards,
                    };
                    let (expected, ties) = query.ordered_best(&graph, &ordered);
                    let actual = query.actual(&graph, &excluded);
                    assert_eq!(
                        actual, expected,
                        "seed {seed} query {case} horizontal={horizontal} forwards={forwards}"
                    );
                    witness.record(&graph, query, &excluded, &ordered, actual, ties);
                }
            }
        }
        receipts.push(format!(
            "{seed} cases={} hits={} ties={} digest={:016x}",
            witness.cases, witness.hits, witness.ties, witness.digest
        ));
    }
    assert_eq!(
        receipts,
        include_str!("nearest-receipts.txt")
            .lines()
            .collect::<Vec<_>>()
    );
    if std::env::var_os("TALA_NEAREST_BETWEEN_TRACE").is_some() {
        for receipt in receipts {
            println!("TALA_SOURCE_NEAREST_BETWEEN {receipt}");
        }
    }
}
