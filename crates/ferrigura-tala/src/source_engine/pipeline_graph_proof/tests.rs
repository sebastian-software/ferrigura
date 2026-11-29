// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline_test.go.
// The fixtures are unmodified internal/testdata/layout GraphJSON from this revision.

use serde_json::Value;

use super::{SourcePipelineGraph, run_source_pipeline_graph};

const SEED: i64 = 123;

fn layout(input: &str) -> Value {
    let request = SourcePipelineGraph {
        graph: serde_json::from_str(input).unwrap(),
        seed: SEED,
        stage_count: None,
    };
    let output = run_source_pipeline_graph(request).unwrap();
    serde_json::from_str(output.get()).unwrap()
}

fn assert_matches_graph(actual: &Value, expected: &Value, path: &str) {
    match (actual, expected) {
        (Value::Array(actual), Value::Array(expected)) => {
            assert_eq!(actual.len(), expected.len(), "{path}");
            for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
                assert_matches_graph(actual, expected, &format!("{path}[{index}]"));
            }
        }
        (Value::Object(actual), Value::Object(expected)) => {
            assert_eq!(actual.len(), expected.len(), "{path}");
            for (key, expected) in expected {
                let field = format!("{path}.{key}");
                let actual = actual.get(key).unwrap_or_else(|| panic!("missing {field}"));
                assert_matches_graph(actual, expected, &field);
            }
        }
        (Value::Number(actual), Value::Number(expected))
            if actual.is_f64() || expected.is_f64() =>
        {
            assert_eq!(
                actual.as_f64().unwrap().to_bits(),
                expected.as_f64().unwrap().to_bits(),
                "{path}: {actual} != {expected}"
            );
        }
        _ => assert_eq!(actual, expected, "{path}"),
    }
}

fn node_order(graph: &Value) -> Vec<i64> {
    graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["id"].as_i64().unwrap())
        .collect()
}

#[test]
fn source_pipeline_original_node_order() {
    let input = include_str!("fixtures/clusters.input.json");
    let pinned = serde_json::from_str(include_str!("fixtures/clusters.exp.json")).unwrap();
    let expected = node_order(&pinned);
    for _ in 0..5 {
        assert_eq!(node_order(&layout(input)), expected);
    }
}

#[test]
fn source_pipeline_original_tree_placement() {
    let input = include_str!("fixtures/deterministic_tree_placement.input.json");
    let expected = serde_json::from_str(include_str!(
        "fixtures/deterministic_tree_placement.exp.json"
    ))
    .unwrap();
    for _ in 0..15 {
        assert_matches_graph(&layout(input), &expected, "deterministic_tree_placement");
    }
}

#[test]
fn source_pipeline_original_loop_goldens() {
    let cases = [
        (
            "self_edges_all_shapes",
            include_str!("fixtures/self_edges_all_shapes.input.json"),
            include_str!("fixtures/self_edges_all_shapes.exp.json"),
        ),
        (
            "self_edges_large",
            include_str!("fixtures/self_edges_large.input.json"),
            include_str!("fixtures/self_edges_large.exp.json"),
        ),
    ];
    for (name, input, expected) in cases {
        let expected = serde_json::from_str(expected).unwrap();
        assert_matches_graph(&layout(input), &expected, name);
    }
}
