// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/symmetry_frames_test.go.

use super::FrameCosts;
use crate::NodeGeometry;
use crate::sizeless::Work;
use crate::sizeless::sized_cost::IncidentEdge;
use crate::sizeless::sized_cost::frames::Abduction;

#[test]
fn wide_recursive_symmetry_keeps_values_across_membership_representations() {
    let graph = WideGraph::new();
    let linear = graph.evaluate(1 << 30);
    assert_eq!(linear.len(), 182);
    assert!(linear.iter().any(|&bits| bits != 0));
    let digest = linear
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |digest, &bits| {
            (digest ^ bits).wrapping_mul(0x100_0000_01b3)
        });
    // The exact Go output includes both checkNeighbors modes, a full sum, and both
    // restored and temporarily rebound topology.
    assert_eq!(digest, 0x13c1_b966_68f2_5dad, "score bits: {linear:016x?}");
    for threshold in [0, 1, 4, 32] {
        assert_eq!(graph.evaluate(threshold), linear, "threshold {threshold}");
    }
}

struct WideGraph {
    bodies: Vec<NodeGeometry>,
    parents: Vec<Option<usize>>,
    edges: Vec<[usize; 2]>,
}

impl WideGraph {
    fn new() -> Self {
        let mut graph = Self {
            bodies: Vec::new(),
            parents: Vec::new(),
            edges: Vec::new(),
        };
        let hub = graph.node(None, 1000.0, 1000.0, 40.0);
        let mut previous = None;
        for index in 0..20 {
            for side in [-1.0, 1.0] {
                let offset = f64::from(100 + 40 * (index % 5));
                let cross = 1005.0 + f64::from(index / 5) * 50.0;
                let along = 1005.0 + side * offset;
                let (x, y) = if index % 2 == 0 {
                    (along, cross)
                } else {
                    (cross, along)
                };
                let node = graph.node(None, x, y, 30.0);
                graph.edges.push([hub, node]);
                if index % 7 == 0 {
                    graph.edges.push([node, hub]);
                }
                if let Some(previous) = previous
                    && index % 3 == 0
                {
                    graph.edges.push([previous, node]);
                }
                previous = Some(node);
            }
        }
        let container = graph.node(None, 1500.0, 1500.0, 300.0);
        for index in 0..3 {
            let child = graph.node(
                Some(container),
                1550.0 + f64::from(index) * 60.0,
                1550.0,
                30.0,
            );
            graph.edges.push([child, hub]);
            graph
                .edges
                .push([child, 2 + usize::try_from(index).unwrap()]);
        }
        graph.edges.push([container, hub]);
        graph
    }

    fn node(&mut self, parent: Option<usize>, x: f64, y: f64, side: f64) -> usize {
        let slot = self.bodies.len();
        self.bodies.push(NodeGeometry {
            id: (slot + 1).to_string(),
            x,
            y,
            width: side,
            height: side,
        });
        self.parents.push(parent);
        slot
    }

    fn evaluate(&self, threshold: usize) -> Vec<u64> {
        let count = self.bodies.len();
        let mut adjacency = vec![Vec::new(); count];
        for (index, &[from, to]) in self.edges.iter().enumerate() {
            adjacency[from].push(incident(index, to, true));
            adjacency[to].push(incident(index, from, false));
        }
        let order: Vec<_> = (0..count).collect();
        let ids: Vec<_> = order
            .iter()
            .map(|&slot| i64::try_from(slot + 1).unwrap())
            .collect();
        let mut workspace =
            FrameCosts::positioned(&adjacency, &order, &ids, &self.parents).unwrap();
        let mut values = Vec::new();
        for restored in [true, false] {
            workspace.restored = restored;
            if !restored {
                workspace.abductions = self
                    .edges
                    .iter()
                    .filter_map(|&[from, to]| {
                        let parent = self.parents[from]?;
                        Some(Abduction {
                            current: [ids[parent], ids[to]],
                            original: [Some(ids[from]), None],
                        })
                    })
                    .collect();
            }
            let mut total = 0.0;
            let mut work = Work::new(u64::MAX);
            for &node in &ids {
                let checked = workspace
                    .symmetry_at(
                        node,
                        &self.bodies,
                        super::PairScan::with_checks(
                            45.0,
                            crate::sizeless::sized_cost::ScoringChecks(None),
                        ),
                        true,
                        threshold,
                        &mut work,
                    )
                    .unwrap();
                let direct = workspace
                    .symmetry_at(
                        node,
                        &self.bodies,
                        super::PairScan::with_checks(
                            45.0,
                            crate::sizeless::sized_cost::ScoringChecks(None),
                        ),
                        false,
                        threshold,
                        &mut work,
                    )
                    .unwrap();
                values.extend([checked.to_bits(), direct.to_bits()]);
                total += checked;
            }
            values.push(total.to_bits());
        }
        values
    }
}

fn incident(index: usize, neighbor: usize, outgoing: bool) -> IncidentEdge {
    IncidentEdge {
        index,
        neighbor,
        directed: false,
        outgoing,
        labeled: false,
        paired_labels: 0,
    }
}
