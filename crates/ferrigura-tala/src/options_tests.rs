// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{adapter,public_api_external}_test.go.

use serde_json::json;

use super::*;
use crate::seed_selection::SeedPlan;

fn empty_graph() -> Graph {
    Graph {
        direction: None,
        nodes: Vec::new(),
        edges: Vec::new(),
    }
}

#[test]
fn default_options_return_independent_seeds() {
    let mut first = default_options();
    let second = default_options();
    first.seeds.as_mut().unwrap()[0] = 99;
    assert_eq!(second.seeds.as_deref(), Some([1, 2, 3].as_slice()));
    assert!((1..=4).contains(&first.max_concurrency));
}

#[test]
fn layout_plan_preserves_source_precedence() {
    let explicit = Options {
        seeds: Some(vec![4, 5]),
        max_concurrency: 1,
    };
    let from_data = SeedPlan::from_options(Some(&json!([9, "9", 8])), &explicit).unwrap();
    assert_eq!(from_data.seeds(), &[9, 8]);
    assert_eq!(from_data.concurrency(), 1);
    let from_options = SeedPlan::from_options(None, &explicit).unwrap();
    assert_eq!(from_options.seeds(), &[4, 5]);

    let defaults = SeedPlan::from_options(None, &default_options()).unwrap();
    assert_eq!(defaults.seeds(), &[1, 2, 3]);
    assert!((1..=defaults.seeds().len()).contains(&defaults.concurrency()));
    let zero = Options::default();
    assert_eq!(SeedPlan::from_options(None, &zero), Ok(defaults));
    let empty = Options {
        seeds: Some(Vec::new()),
        ..Options::default()
    };
    assert_eq!(
        SeedPlan::from_options(None, &empty),
        Err(PlanError::EmptySeeds)
    );
    assert_eq!(
        SeedPlan::from_options(Some(&json!([8, 9])), &zero)
            .unwrap()
            .seeds(),
        &[8, 9]
    );
}

#[test]
fn layout_plan_rejects_invalid_input() {
    let options = Options {
        seeds: Some(vec![7]),
        max_concurrency: 0,
    };
    for (data, expected, error_message) in [
        (json!("1"), PlanError::InvalidGraphSeeds, "must be a list"),
        (
            json!([1, "nope"]),
            PlanError::InvalidSeed { index: 1 },
            "index 1",
        ),
        (
            json!(["9223372036854775808"]),
            PlanError::InvalidSeed { index: 0 },
            "signed 64-bit",
        ),
        (json!([]), PlanError::EmptySeeds, "at least one"),
        (
            json!(vec![0; 65]),
            PlanError::TooManyEntries,
            "at most 64 seed entries",
        ),
    ] {
        let error = SeedPlan::from_options(Some(&data), &options).unwrap_err();
        assert_eq!(error, expected);
        assert!(error.to_string().contains(error_message));
    }

    let seed_options = |max_concurrency| Options {
        seeds: Some(vec![1, 2]),
        max_concurrency,
    };
    for concurrency in [-1, 17] {
        let error = SeedPlan::from_options(None, &seed_options(concurrency)).unwrap_err();
        assert_eq!(error, PlanError::InvalidConcurrency);
        assert!(error.to_string().contains("MaxConcurrency"));
    }
    assert_eq!(
        SeedPlan::from_options(None, &seed_options(16))
            .unwrap()
            .concurrency(),
        2
    );
}

#[test]
fn canceled_layout_precedes_seed_resolution() {
    let invalid = json!(["invalid"]);
    assert_eq!(
        layout_with_options(&empty_graph(), Some(&invalid), &Options::default(), || {
            true
        }),
        Err(Error::Cancelled)
    );
    assert_eq!(
        layout_with_options(&empty_graph(), Some(&invalid), &Options::default(), || {
            false
        }),
        Err(Error::InvalidOptions(PlanError::InvalidSeed { index: 0 }))
    );
}

#[test]
fn zero_options_lay_out_an_empty_graph() {
    use crate::{Layout, Options, layout_with_options};

    let graph = empty_graph();
    let output = layout_with_options(&graph, None, &Options::default(), || false).unwrap();
    assert_eq!(
        output,
        Layout {
            nodes: Vec::new(),
            edges: Vec::new(),
        }
    );
    assert_eq!(output, layout(&graph).unwrap());
}

fn transaction_graph() -> Graph {
    serde_json::from_value(json!({
        "direction": null,
        "nodes": [
            {"id": "a", "isGroup": false, "shape": "rect", "width": 100, "height": 60,
             "label": "", "labelWidth": 0, "labelHeight": 0},
            {"id": "b", "isGroup": false, "shape": "rect", "width": 100, "height": 60,
             "label": "", "labelWidth": 0, "labelHeight": 0}
        ],
        "edges": [
            {"id": "a-b", "source": "a", "target": "b", "sourceArrow": false,
             "targetArrow": true, "label": "", "labelWidth": 0, "labelHeight": 0}
        ]
    }))
    .unwrap()
}

#[test]
fn cancelled_layout_keeps_the_original_lifeline_endpoint() {
    let mut graph = transaction_graph();
    graph.edges.push(Edge {
        id: "a-lifeline".into(),
        source: "a".into(),
        target: "a-lifeline-end-2251863791".into(),
        source_arrow: false,
        target_arrow: false,
        label: String::new(),
        label_width: 0.0,
        label_height: 0.0,
    });
    let before = format!("{graph:?}");
    let options = Options {
        seeds: Some(vec![1]),
        max_concurrency: 1,
    };
    assert_eq!(
        layout_with_options(&graph, None, &options, || true),
        Err(Error::Cancelled)
    );
    assert_eq!(format!("{graph:?}"), before);
}

#[test]
fn layout_observes_cancellation_during_graph_translation() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let graph = transaction_graph();
    let options = Options {
        seeds: Some(vec![1]),
        max_concurrency: 1,
    };
    let polls = AtomicUsize::new(0);
    let cancelled = || polls.fetch_add(1, Ordering::Relaxed) == 6;
    assert_eq!(
        layout_with_options(&graph, None, &options, cancelled),
        Err(Error::Cancelled)
    );
    assert!(layout_with_options(&graph, None, &options, || false).is_ok());
}

#[test]
fn layout_is_deterministic_across_concurrency() {
    let transaction_graph = transaction_graph();
    let compound = serde_json::from_str(include_str!(
        "../../../tools/tala-pilot/fixtures/framed-hub.measured.json"
    ))
    .unwrap();
    for graph in [&transaction_graph, &compound] {
        let run = |max_concurrency| {
            let options = Options {
                seeds: Some(vec![1, 2, 3]),
                max_concurrency,
            };
            let layout = layout_with_options(graph, None, &options, || false).unwrap();
            serde_json::to_vec(&layout).unwrap()
        };
        assert_eq!(run(1), run(3));
    }
}

#[test]
fn selected_layout_uses_the_graph_seed() {
    let graph = serde_json::from_str(include_str!(
        "../../../tools/tala-pilot/fixtures/framed-hub.measured.json"
    ))
    .unwrap();
    let options = Options {
        seeds: Some(vec![3]),
        max_concurrency: 1,
    };
    let seeded = layout_with_options(&graph, Some(&json!(["1", 1])), &options, || false).unwrap();
    assert_eq!(
        seeded,
        compound::selected_layout_for_seed(&graph, 1)
            .unwrap()
            .layout
    );
    let option_only = layout_with_options(&graph, None, &options, || false).unwrap();
    assert_eq!(
        option_only,
        compound::selected_layout_for_seed(&graph, 3)
            .unwrap()
            .layout
    );
    assert_ne!(seeded, option_only);
}

#[test]
fn example_layout_keeps_a_single_measured_node_at_the_origin() {
    let mut graph = empty_graph();
    graph.nodes.push(Node {
        id: "a".into(),
        parent_id: None,
        direction: None,
        is_group: false,
        shape: "rect".into(),
        width: 100.0,
        height: 60.0,
        label: String::new(),
        label_width: 0.0,
        label_height: 0.0,
    });
    let mut options = default_options();
    options.seeds = Some(vec![1]);
    let laid_out = layout_with_options(&graph, None, &options, || false).unwrap();
    assert_eq!(laid_out.nodes.len(), 1);
    let node = &laid_out.nodes[0];
    assert_eq!(node.id, "a");
    assert_eq!(format!("{:.0} {:.0}", node.x, node.y), "0 0");
    assert_eq!(
        [node.x, node.y, node.width, node.height],
        [0.0, 0.0, 100.0, 60.0]
    );
    assert!(laid_out.edges.is_empty());
}
