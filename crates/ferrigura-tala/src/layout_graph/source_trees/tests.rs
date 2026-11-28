// SPDX-License-Identifier: MPL-2.0
// Source fixtures: D2 b463ea5, internal/trees/domain_test.go and the pinned
// live observer in tools/tala-pilot/trace-source-preprocess-trees-test.go.txt.

use serde::Deserialize;

use super::{TreePreprocessInput, tree_preprocess_checkpoint};

#[derive(Deserialize)]
struct Case {
    name: String,
    input: TreePreprocessInput,
    expected: serde_json::Value,
}

fn check(name: &str, extract_only: bool) {
    let cases: Vec<Case> = serde_json::from_str(include_str!("testdata/preprocess.json")).unwrap();
    let case = cases
        .into_iter()
        .find(|case| case.name == name && case.input.extract_only == extract_only)
        .unwrap();
    assert_eq!(
        serde_json::to_value(tree_preprocess_checkpoint(case.input).unwrap()).unwrap(),
        case.expected,
        "{name}"
    );
}

#[test]
fn extract_trees_directed() {
    check("directed", true);
}

#[test]
fn extract_trees_undirected() {
    check("undirected", true);
}

#[test]
fn extract_trees_mixed() {
    check("mixed", true);
}

#[test]
fn extract_directed_pair() {
    check("directed-pair", true);
}

#[test]
fn extract_line_graph() {
    check("line", true);
}

#[test]
fn extract_directed_graph_1() {
    check("directed-1", true);
}

#[test]
fn extract_directed_graph_2() {
    check("directed-2", true);
}

#[test]
fn extract_directed_graph_3() {
    check("directed-3", true);
}

#[test]
fn sql_table_keeps_only_its_reachable_component() {
    check("sql-table", true);
    check("table-near-component-and-fixed-junction", false);
}

#[test]
fn complete_preprocess_reconnects_only_linear_attached_roots_in_source_order() {
    check("mixed", false);
    check("sequence-sentinel-restores-line-branches", false);
}

#[test]
fn complete_preprocess_respects_nested_hierarchy_and_raw_arrowhead_identity() {
    check("per-container-hierarchy-and-reverse-dfs", false);
    check("raw-arrowhead-and-self-edge", false);
    check("empty-and-none-are-distinct", false);
}
