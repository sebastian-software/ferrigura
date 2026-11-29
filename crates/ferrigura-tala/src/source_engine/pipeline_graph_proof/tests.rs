// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline_test.go.
// The fixtures are unmodified internal/testdata/layout GraphJSON from this revision.

use serde_json::Value;

use super::{SourcePipelineGraph, run_source_pipeline_graph};

#[path = "tests/ovg.rs"]
mod ovg;

const SEED: i64 = 123;

fn layout(input: &str) -> Value {
    layout_with_seed(input, SEED)
}

fn layout_with_seed(input: &str, seed: i64) -> Value {
    let request = SourcePipelineGraph {
        graph: serde_json::from_str(input).unwrap(),
        seed,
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

#[test]
fn source_pipeline_original_graphs_match_across_seeds() {
    #[derive(serde::Deserialize)]
    struct SeededGraph {
        fixture: String,
        seed: i64,
        graph: Value,
    }

    let expected: Vec<SeededGraph> =
        serde_json::from_str(include_str!("fixtures/seeded.go.json")).unwrap();
    assert_eq!(expected.len(), 12);
    for SeededGraph {
        fixture,
        seed,
        graph,
    } in expected
    {
        let input = match fixture.as_str() {
            "clusters" => include_str!("fixtures/clusters.input.json"),
            "hierarchy_subgraphs" => include_str!("fixtures/hierarchy_subgraphs.input.json"),
            "simple_container_hierarchy" => {
                include_str!("fixtures/simple_container_hierarchy.input.json")
            }
            "tree-n-seq" => include_str!("fixtures/tree-n-seq.input.json"),
            _ => panic!("unknown seeded fixture {fixture}"),
        };
        assert_matches_graph(
            &layout_with_seed(input, seed),
            &graph,
            &format!("{fixture}/{seed}"),
        );
    }
}

#[test]
fn source_pipeline_original_benchmark_graphs_decode() {
    #[derive(serde::Deserialize)]
    struct BenchmarkFixture {
        file: String,
        nodes: usize,
        edges: usize,
        graph: Box<serde_json::value::RawValue>,
    }

    let fixtures: Vec<BenchmarkFixture> =
        serde_json::from_str(include_str!("fixtures/benchmark-go.json")).unwrap();
    assert_eq!(fixtures.len(), 19);
    for fixture in fixtures {
        // An empty stage plan exercises only the original GraphJSON boundary.
        let request = SourcePipelineGraph {
            graph: fixture.graph,
            seed: SEED,
            stage_count: Some(0),
        };
        let output = run_source_pipeline_graph(request)
            .unwrap_or_else(|error| panic!("{}: {error}", fixture.file));
        let graph: Value = serde_json::from_str(output.get()).unwrap();
        assert_eq!(
            graph["nodes"].as_array().unwrap().len(),
            fixture.nodes,
            "{}",
            fixture.file
        );
        assert_eq!(
            graph["edges"].as_array().unwrap().len(),
            fixture.edges,
            "{}",
            fixture.file
        );
    }
}

#[test]
fn source_pipeline_original_autolayout_regressions() {
    #[derive(serde::Deserialize)]
    struct Regression {
        fixture: String,
        seed: i64,
        input: Box<serde_json::value::RawValue>,
        graph: Value,
        arm64: Option<Value>,
    }

    let cases: Vec<Regression> =
        serde_json::from_str(include_str!("fixtures/regression.go.json")).unwrap();
    assert_eq!(cases.len(), 18);
    for case in cases {
        let expected = if cfg!(target_arch = "aarch64") {
            case.arm64.as_ref().unwrap_or(&case.graph)
        } else {
            &case.graph
        };
        let request = SourcePipelineGraph {
            graph: case.input,
            seed: case.seed,
            stage_count: None,
        };
        let output = run_source_pipeline_graph(request)
            .unwrap_or_else(|error| panic!("{}: {error}", case.fixture));
        let graph = serde_json::from_str(output.get()).unwrap();
        assert_matches_graph(&graph, expected, &case.fixture);
    }
}

#[test]
fn source_pipeline_original_corpus_routes_within_calibrated_work() {
    use crate::layout_graph::source_views::route_stage::{
        route_component::observe_search_work, route_search_work::MAX_ROUTE_SEARCH_WORK,
    };

    #[derive(serde::Deserialize)]
    struct Fixture {
        name: String,
        graph: Box<serde_json::value::RawValue>,
    }

    let mut cases: Vec<Fixture> =
        serde_json::from_str(include_str!("fixtures/route-work.go.json")).unwrap();
    let existing = [
        ("clusters", include_str!("fixtures/clusters.input.json")),
        (
            "deterministic_tree_placement",
            include_str!("fixtures/deterministic_tree_placement.input.json"),
        ),
        (
            "self_edges_all_shapes",
            include_str!("fixtures/self_edges_all_shapes.input.json"),
        ),
        (
            "self_edges_large",
            include_str!("fixtures/self_edges_large.input.json"),
        ),
        (
            "hierarchy_subgraphs",
            include_str!("fixtures/hierarchy_subgraphs.input.json"),
        ),
        (
            "simple_container_hierarchy",
            include_str!("fixtures/simple_container_hierarchy.input.json"),
        ),
        ("tree-n-seq", include_str!("fixtures/tree-n-seq.input.json")),
    ];
    cases.extend(existing.map(|(name, input)| Fixture {
        name: name.to_owned(),
        graph: serde_json::from_str(input).unwrap(),
    }));
    assert_eq!(cases.len(), 34);

    let mut sampled = 0;
    let mut peak = 0;
    for Fixture { name, graph } in cases {
        let request = SourcePipelineGraph {
            graph,
            seed: SEED,
            stage_count: None,
        };
        let (result, samples) = observe_search_work(|| run_source_pipeline_graph(request));
        result.unwrap_or_else(|error| panic!("{name}: {error}"));
        let case_peak = samples.iter().copied().max().unwrap_or_default();
        assert!(case_peak <= 5_157_522, "{name}: {case_peak} units");
        sampled += samples.len();
        peak = peak.max(case_peak);
    }
    assert!(sampled > 0);
    assert_eq!(MAX_ROUTE_SEARCH_WORK, 120_000_000);
    println!("Native route search corpus: cases=34 flavor samples={sampled} peak={peak}");
}

#[test]
fn source_pipeline_original_fuzz_corpus_matches_graph_and_codec_invariants() {
    use serde_json::value::RawValue;

    #[derive(serde::Deserialize)]
    struct FuzzCase {
        name: String,
        seed: i64,
        input: Box<RawValue>,
        output: Value,
    }

    let cases: Vec<FuzzCase> = serde_json::from_str(include_str!("fixtures/fuzz.go.json")).unwrap();
    assert_eq!(cases.len(), 38);
    let round_trip = |graph: &RawValue, seed| {
        let copy = SourcePipelineGraph {
            graph: serde_json::from_str(graph.get()).unwrap(),
            seed,
            stage_count: Some(0),
        };
        let copied = run_source_pipeline_graph(copy).unwrap();
        serde_json::from_str::<Value>(copied.get()).unwrap()
    };
    for case in cases {
        let input = serde_json::from_str(case.input.get()).unwrap();
        assert_matches_graph(&round_trip(&case.input, case.seed), &input, &case.name);

        let request = SourcePipelineGraph {
            graph: case.input,
            seed: case.seed,
            stage_count: None,
        };
        let after = run_source_pipeline_graph(request)
            .unwrap_or_else(|error| panic!("{}: {error}", case.name));
        let actual = serde_json::from_str(after.get()).unwrap();
        assert_matches_graph(&actual, &case.output, &case.name);
        assert_matches_graph(&round_trip(&after, case.seed), &actual, &case.name);
    }
}
