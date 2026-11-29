// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/ovg_routing_integration_test.go.

use serde::Deserialize;
use serde_json::Value;

use super::SEED;
use crate::layout_graph::LayoutGraph;
use crate::layout_graph::source_views::GraphArena;
use crate::limits::Cancellation;
use crate::source_engine::{SourceStartup, pipeline, transaction_work};

#[derive(Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
struct VisibilityReceipt {
    nodes: usize,
    edges: usize,
    point_bits: String,
    edge_bits: String,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    visibility: Vec<VisibilityReceipt>,
}

#[test]
fn source_pipeline_original_ovg_snapshots_match_all_goldens() {
    let cases: Vec<Case> = serde_json::from_str(include_str!("ovg/snapshots.json")).unwrap();
    assert_eq!(cases.len(), 10);
    let mut failures = Vec::new();
    for Case { name, visibility } in cases {
        let input = match name.as_str() {
            "all_shapes" => include_str!("ovg/all_shapes.input.json"),
            "basic_tree" => include_str!("ovg/basic_tree.input.json"),
            "cluster_edge_balance" => include_str!("ovg/cluster_edge_balance.input.json"),
            "clusters" => include_str!("ovg/clusters.input.json"),
            "dense" => include_str!("ovg/dense.input.json"),
            "hierarchy_4_levels_1_source" => {
                include_str!("ovg/hierarchy_4_levels_1_source.input.json")
            }
            "hierarchy_subgraphs" => include_str!("ovg/hierarchy_subgraphs.input.json"),
            "large_hierarchy" => include_str!("ovg/large_hierarchy.input.json"),
            "larger_tree" => include_str!("ovg/larger_tree.input.json"),
            "sql_tables" => include_str!("ovg/sql_tables.input.json"),
            _ => panic!("unknown original OVG fixture {name}"),
        };
        let result = run_with_visibility(input).map(|actual| {
            if let Ok(directory) = std::env::var("TALA_ENGINE_OVG_DUMP") {
                std::fs::write(
                    format!("{directory}/{name}.json"),
                    serde_json::to_vec(&actual).unwrap(),
                )
                .unwrap();
            }
            actual.iter().map(receipt).collect::<Vec<_>>()
        });
        match result {
            Ok(actual) if actual == visibility => {}
            Ok(actual) => failures.push(format!("{name}: got {actual:?}, want {visibility:?}")),
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn run_with_visibility(input: &str) -> Result<Vec<Value>, String> {
    let cancellation = Cancellation::Signal(&|| None);
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
    });
    GraphArena::unmarshal_source_graph(input.as_bytes(), Some(&mut arena), Some(cancellation))
        .map_err(|error| error.to_string())?;
    let mut workspace = SourceStartup::new(arena, SEED);
    workspace.store_routing_snapshots = true;
    let mut work = transaction_work(cancellation).map_err(|error| error.to_string())?;
    pipeline::run_stages(&mut workspace, None, &mut work, None)
        .map_err(|error| crate::source_engine::stage_error(error).to_string())?;
    let snapshots = workspace
        .routing_stage
        .take_snapshots()
        .ok_or("no snapshots")?;
    if snapshots.is_empty() {
        return Err("no snapshots".into());
    }
    Ok(snapshots
        .iter()
        .map(|snapshot| serde_json::to_value(&snapshot.visibility).unwrap())
        .collect())
}

fn receipt(visibility: &Value) -> VisibilityReceipt {
    let nodes = visibility["nodes"].as_array().unwrap();
    let edges = visibility["edges"].as_array().unwrap();
    VisibilityReceipt {
        nodes: nodes.len(),
        edges: edges.len(),
        point_bits: fingerprint(nodes.iter()),
        edge_bits: fingerprint(edges.iter().flat_map(|edge| [&edge["from"], &edge["to"]])),
    }
}

fn fingerprint<'a>(points: impl IntoIterator<Item = &'a Value>) -> String {
    let digest = points
        .into_iter()
        .flat_map(|point| [&point["x"], &point["y"]])
        .fold(0xcbf2_9ce4_8422_2325_u64, |digest, coord| {
            (digest ^ coord.as_f64().unwrap().to_bits()).wrapping_mul(1_099_511_628_211)
        });
    format!("{digest:016x}")
}
