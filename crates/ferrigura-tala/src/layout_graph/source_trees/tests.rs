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

fn check_transaction(length: usize, injection: serde_json::Value, outcome: &str, polls: usize) {
    use serde_json::{Value, json};

    let ids: Vec<_> = [1, 2, 3].into_iter().chain(10..(10 + length)).collect();
    let nodes: Vec<_> = ids
        .iter()
        .map(|&id| {
            json!({
                "id": id,
                "parent": None::<i32>,
                "topLeft": [id * 20, 0],
                "fixed": false,
                "table": false,
                "isContainer": false,
                "forceHierarchy": false,
                "nears": [],
                "active": true,
                "ownsGraph": true
            })
        })
        .collect();
    let sources = [(1, 2), (2, 3), (3, 1), (1, 10)]
        .into_iter()
        .chain((10..10 + length - 1).map(|id| (id, id + 1)));
    let edges: Vec<_> = sources
        .enumerate()
        .map(|(index, (from, to))| {
            json!({
                "id": 100 + index,
                "from": from,
                "to": to,
                "arrows": ["", ""],
                "route": [[from * 20, 0], [to * 20, 0]]
            })
        })
        .collect();
    let mut input = injection;
    input["graph"] = json!({
        "nodes": nodes,
        "edges": edges,
        "containers": [[Value::Null, ids]],
        "sequences": [],
        "rootHierarchy": false,
        "extractOnly": false
    });
    let capture =
        super::tree_transaction_checkpoint(serde_json::from_value(input).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(capture).unwrap(),
        json!({"outcome": outcome, "polls": polls, "restored": outcome != "ok"})
    );
}

#[test]
fn cancellation_after_fringe_removal_restores_exact_topology() {
    check_transaction(8, serde_json::json!({"cancelAt": 26}), "cancelled", 26);
}

#[test]
fn cancellation_after_tree_map_mutation_restores_exact_topology() {
    check_transaction(8, serde_json::json!({"cancelAt": 35}), "cancelled", 35);
}

#[test]
fn cancellation_after_reconnect_restores_exact_topology() {
    check_transaction(8, serde_json::json!({"cancelAt": 36}), "cancelled", 36);
}

#[test]
fn panic_after_mutation_restores_exact_topology() {
    check_transaction(8, serde_json::json!({"panicAt": 26}), "panic", 26);
}

#[test]
fn injected_work_limit_after_mutation_is_atomic() {
    check_transaction(80, serde_json::json!({"limit": 2480}), "work-limit", 145);
}

#[test]
fn successful_transaction_uses_the_pinned_poll_order() {
    check_transaction(8, serde_json::json!({}), "ok", 39);
}
