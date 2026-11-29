// SPDX-License-Identifier: MPL-2.0
// Source case: D2 b463ea5, internal/placementcost/edge_length_inline_test.go.

use std::sync::Arc;

use super::super::{GraphArena, SourceEdgeAbduction};
use super::*;
use crate::Point;
use crate::go_rand::GoRand;
use crate::layout_graph::source_clusters::stage::add_clusters;
use crate::layout_graph::source_views::{HerdAssignment, HerdId, HerdOrientation};
use crate::layout_graph::{HerdSide, Label};
use crate::limits::{MAX_ENGINE_WORK_UNITS, WorkGuard, scoring::ScoringPoll};

struct PositionedBody {
    width: f64,
    height: f64,
    point: Point,
    parent: Option<usize>,
    container: bool,
}

fn draw(random: &mut GoRand, upper: usize) -> f64 {
    f64::from(u32::try_from(random.int31n(upper)).unwrap())
}

fn point(random: &mut GoRand, upper: usize, offset: f64) -> Point {
    Point {
        x: 20.0 * draw(random, upper) - offset,
        y: 20.0 * draw(random, upper) - offset,
    }
}

fn random_graph(random: &mut GoRand, clusters: bool) -> GraphArena {
    let mut bodies = Vec::new();
    for index in 0..4 {
        let width = 300.0 + draw(random, 400);
        let height = 200.0 + draw(random, 300);
        let point = point(random, 100, 1000.0);
        let parent = (random.int31n(2) == 0 && index > 0).then(|| random.int31n(index));
        bodies.push(PositionedBody {
            width,
            height,
            point,
            parent,
            container: true,
        });
    }
    let count = 12 + random.int31n(20);
    for _ in 0..count {
        let mut width = 20.0 + 20.0 * draw(random, 3);
        let height = 20.0 + 20.0 * draw(random, 2);
        if random.int31n(15) == 0 {
            width = -width;
        }
        let point = point(random, 60, 600.0);
        let parent = (random.int31n(3) == 0).then(|| random.int31n(4));
        bodies.push(PositionedBody {
            width,
            height,
            point,
            parent,
            container: false,
        });
    }
    let count = bodies.len();
    let mut pairs = Vec::new();
    let mut captions = Vec::new();
    for from in 0..count {
        let mut k = 0;
        while k < 1 + random.int31n(3) {
            k += 1;
            let to = random.int31n(count);
            if to == from {
                continue;
            }
            pairs.push([from, to]);
            captions.push(random.int31n(4) == 0);
        }
    }
    let mut graph = arena(count, &pairs);
    let root = graph.root();
    graph.containers_mut(root).clear();
    for (index, body) in bodies.into_iter().enumerate() {
        let record = &mut graph.ordered_graph.nodes[index];
        record.width = body.width;
        record.height = body.height;
        record.parent = body.parent;
        graph.node_state[index].top_left = Some(body.point);
        graph.node_state[index].is_container = body.container;
        graph.node_state[index].source_shape_is_unset = true;
        graph
            .containers_mut(root)
            .entry(body.parent)
            .or_default()
            .push(index);
        if let Some(parent) = body.parent {
            graph.ordered_graph.nodes[parent].children.push(index);
        }
    }
    for (edge, caption) in graph.ordered_graph.edges.iter_mut().zip(captions) {
        edge.id = 0;
        edge.target_arrow = false;
        if caption {
            edge.label = Some(Label {
                text: "label".into(),
                width: 20.0,
                height: 8.0,
            });
        }
        edge.absolute_id.clear();
    }
    graph.node_state[count - 1].nears.insert(count - 2);
    graph.node_state[count - 2].nears.insert(count - 1);
    graph.node_state[count - 3].herd = Some(HerdId(0));
    graph.herd_records.push(HerdAssignment {
        orientation: HerdOrientation::Side(HerdSide::Left),
        value: -50.0,
        ..Default::default()
    });
    let siblings = graph.tables.common_uncle_siblings.insert(
        [(
            count - 4,
            Arc::new(vec![count - 4, count - 5, count - 6].into()),
        )]
        .into(),
    );
    graph.view_mut(root).entities.common_uncle_siblings = Some(siblings);
    graph.compute_cell_size(root);
    if clusters {
        let seed = i64::try_from(random.int63()).unwrap();
        let mut cluster_random = GoRand::new(seed);
        let mut work = WorkGuard::new(
            Cancellation::None,
            "AutolayoutTransactions",
            MAX_ENGINE_WORK_UNITS,
        )
        .unwrap();
        add_clusters(
            &mut graph,
            root,
            1,
            &mut cluster_random,
            Cancellation::None,
            &mut work,
        )
        .unwrap();
    }
    graph
}

#[test]
fn source_node_edge_length_inline_matches_original_runtime_cases() {
    let mut random = GoRand::new(11);
    let mut receipt = ReferenceReceipt::new();
    for trial in 0..60 {
        let mut graph = random_graph(&mut random, trial % 2 == 1);
        let root = graph.root();
        let mut abductions = Vec::new();
        for &slot in &graph.view(root).edges {
            let edge = &graph.ordered_graph.edges[slot];
            if let Some(frame) = graph.ordered_graph.nodes[edge.from].parent
                && random.int31n(2) == 0
            {
                abductions.push(SourceEdgeAbduction {
                    identity: SourceEdgeAbduction::new_identity(),
                    edge: slot,
                    original_from: Some(edge.from),
                    original_to: None,
                    current_from: Some(frame),
                    current_to: Some(edge.to),
                });
            }
        }
        let nodes = graph.view(root).nodes.clone();
        receipt.trial_rows = 0;
        for (profile, options) in [
            SourceEdgeLengthOptions::POSITIONED,
            SourceEdgeLengthOptions {
                include_node_sizes: true,
                enforce_minimum_gap: true,
                ..Default::default()
            },
            SourceEdgeLengthOptions {
                abductions: (!abductions.is_empty()).then_some(&abductions),
                ..SourceEdgeLengthOptions::POSITIONED
            },
            SourceEdgeLengthOptions::SIZELESS,
        ]
        .into_iter()
        .enumerate()
        {
            for &node in &nodes {
                if random.int31n(4) == 0 {
                    let odd = nodes[random.int31n(nodes.len())];
                    for target in [node, odd] {
                        let old = graph.node_state[target].top_left.unwrap();
                        let old_width = graph.ordered_graph.nodes[target].width;
                        let value = [
                            f64::INFINITY,
                            f64::NEG_INFINITY,
                            f64::from_bits(0x7ff8_0000_0000_0001),
                            -1e308,
                            1e308,
                        ][random.int31n(5)];
                        match random.int31n(3) {
                            0 => graph.node_state[target].top_left.as_mut().unwrap().x = value,
                            1 => graph.node_state[target].top_left.as_mut().unwrap().y = value,
                            _ => graph.ordered_graph.nodes[target].width = value,
                        }
                        compare(&mut graph, trial, profile, node, options, &mut receipt);
                        graph.node_state[target].top_left = Some(old);
                        graph.ordered_graph.nodes[target].width = old_width;
                    }
                }
                compare(&mut graph, trial, profile, node, options, &mut receipt);
            }
        }
        assert!(receipt.trial_rows >= 4 * nodes.len());
    }
    assert_eq!(receipt.rows, 9078);
    // Fingerprints from the pinned source, including every score and poll.
    if cfg!(target_arch = "aarch64") {
        assert_eq!(receipt.fingerprint, 0x02c8_cf94_0c0e_4db8);
    } else if cfg!(target_arch = "x86_64") {
        assert_eq!(receipt.fingerprint, 0x4e7d_8db8_6f9a_013d);
    }
}

struct ReferenceReceipt {
    rows: usize,
    trial_rows: usize,
    fingerprint: u64,
    trace: bool,
}

impl ReferenceReceipt {
    fn new() -> Self {
        Self {
            rows: 0,
            trial_rows: 0,
            fingerprint: 0xcbf2_9ce4_8422_2325,
            trace: std::env::var_os("TALA_TRACE_SCORING_INLINE").is_some(),
        }
    }

    fn observe(&mut self, row: serde_json::Value) {
        let text = row.to_string();
        for byte in text.bytes().chain(*b"\n") {
            self.fingerprint = (self.fingerprint ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        if self.trace {
            println!("TALA_SOURCE_SCORING_INLINE {text}");
        }
        self.rows += 1;
        self.trial_rows += 1;
    }
}

fn compare(
    graph: &mut GraphArena,
    trial: usize,
    profile: usize,
    node: usize,
    options: SourceEdgeLengthOptions<'_>,
    receipt: &mut ReferenceReceipt,
) {
    let calls = Cell::new(0);
    let count = || {
        calls.set(calls.get() + 1);
        None
    };
    let context = Cancellation::Poll(&count);
    let poll = ScoringPoll::deferred(context);
    let got = graph
        .source_node_edge_length_polled(node, options, &poll)
        .unwrap();
    let expected_calls = calls.replace(0);
    assert_eq!(expected_calls, poll.checkpoints());
    let repeated = graph
        .source_node_edge_length(node, options, context)
        .unwrap();
    assert_eq!(calls.get(), expected_calls + 1);
    assert_eq!(got.to_bits(), repeated.to_bits());

    let mut cancelled = Vec::new();
    for boundary in [
        0,
        1,
        2,
        expected_calls / 2,
        expected_calls.saturating_sub(1),
    ] {
        if boundary >= expected_calls {
            continue;
        }
        let calls = Cell::new(0);
        let cancel = || {
            let before = calls.get();
            calls.set(before + 1);
            (before >= boundary).then_some(CancelReason::Cancelled)
        };
        let poll = ScoringPoll::deferred(Cancellation::Poll(&cancel));
        let error = graph
            .source_node_edge_length_polled(node, options, &poll)
            .unwrap_err();
        assert_eq!(
            error.kind,
            WorkErrorKind::Cancelled(CancelReason::Cancelled)
        );
        assert_eq!(calls.get(), boundary + 1);
        cancelled.push(calls.get());
    }

    receipt.observe(serde_json::json!([
        trial,
        profile,
        graph.ordered_graph.nodes[node].id.to_string(),
        receipt.trial_rows,
        format!("{:016x}", got.to_bits()),
        expected_calls,
        cancelled
    ]));
}
