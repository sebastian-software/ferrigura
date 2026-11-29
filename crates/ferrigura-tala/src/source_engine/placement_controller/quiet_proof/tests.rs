// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{optimizer_quiet,optimizer_search3}_test.go.

use serde_json::{Map, Value, json};

use super::{QuietPlacementInput, QuietPlacementMode::*, QuietPlacementResult, replay};
use crate::go_rand::GoRand;

#[test]
fn source_quiet_skips_match_full_search() {
    let mut totals = [0; 2];
    let mut memo_checks = 0;
    for seed in 900..920 {
        let graph = random_place_graph(seed);
        let full = place(seed, &graph, QuietAll);
        let skip = place(seed, &graph, QuietSkip);
        let verify = place(seed, &graph, QuietVerify);
        assert_eq!(skip.geometry, full.geometry, "skipping at seed {seed}");
        assert_eq!(verify.geometry, full.geometry, "verifying seed {seed}");
        assert_eq!(skip.counts.quiet_swaps, verify.counts.quiet_swaps, "{seed}");
        assert_eq!(
            skip.counts.quiet_transposes, verify.counts.quiet_transposes,
            "{seed}"
        );
        assert_eq!(full.counts.quiet_swaps, 0, "{seed}");
        assert_eq!(full.counts.quiet_transposes, 0, "{seed}");
        totals[0] += skip.counts.quiet_swaps;
        totals[1] += skip.counts.quiet_transposes;
        memo_checks += verify.counts.memo_checks;
    }
    assert!(totals[0] > 0 && totals[1] > 0);
    assert!(memo_checks > 0);
}

#[test]
fn source_score_memo_placement_matches_without() {
    let mut hits = 0;
    let mut lower_bounds = 0;
    for seed in 300..330 {
        let graph = random_place_graph(seed);
        let without = place(seed, &graph, QuietAll);
        let with = place(seed, &graph, QuietVerify);
        assert_eq!(with.geometry, without.geometry, "{seed}");
        hits += with.counts.memo_checks;
        lower_bounds += with.counts.memo_lower_bounds;
    }
    assert!(hits > 0 && lower_bounds > 0);
}

#[test]
fn source_idle_levels_match_full_passes() {
    let mut isolated = 0;
    for seed in 1300..1330 {
        let graph = random_place_graph(seed);
        let full = place(seed, &graph, IdleAll);
        let skip = place(seed, &graph, IdleSkip);
        assert_eq!(full.geometry, skip.geometry, "{seed}");
        isolated += skip.isolated;
    }
    assert!(isolated > 0);
}

#[test]
fn source_known_no_op_compactions_match_full_schedule() {
    let mut skipped = 0;
    for seed in 1700..1720 {
        let graph = random_place_graph(seed);
        let full = place(seed, &graph, CompactionAll);
        let skip = place(seed, &graph, CompactionSkip);
        let verify = place(seed, &graph, CompactionVerify);
        assert_eq!(skip.geometry, full.geometry, "skipping at seed {seed}");
        assert_eq!(verify.geometry, full.geometry, "verifying seed {seed}");
        assert_eq!(
            skip.counts.compaction_skips, verify.counts.compaction_skips,
            "{seed}"
        );
        assert_eq!(full.counts.compaction_skips, 0, "{seed}");
        skipped += skip.counts.compaction_skips;
    }
    assert!(skipped > 0);
}

pub(crate) fn score_table_cache_placement_receipt(seed: i64) -> Value {
    let result = replay(QuietPlacementInput {
        seed,
        graph: random_place_graph(seed),
        mode: QuietSkip,
    })
    .unwrap();
    json!({"seed": seed, "status": result.status, "geometry": result.geometry})
}

fn place(seed: i64, graph: &str, mode: super::QuietPlacementMode) -> QuietPlacementResult {
    let result = replay(QuietPlacementInput {
        seed,
        graph: graph.to_owned(),
        mode,
    })
    .unwrap();
    assert_eq!(result.status, "ok", "seed {seed}");
    assert_eq!(result.counts.mismatches, 0, "seed {seed}");
    result
}

#[derive(Default)]
struct Fixture {
    nodes: Vec<Value>,
    parents: Vec<usize>,
    edges: Vec<Value>,
    containers: Map<String, Value>,
}

impl Fixture {
    fn add(&mut self, parent: usize, width: usize, height: usize) -> usize {
        let id = self.nodes.len() + 1;
        self.nodes.push(
            json!({"id": id, "width": width, "height": height, "topLeft": null, "shapeType": ""}),
        );
        self.parents.push(parent);
        self.containers
            .entry(parent.to_string())
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .unwrap()
            .push(json!(id));
        id
    }

    fn connect(&mut self, from: usize, to: usize, triangle: bool, label: Option<usize>) {
        let id = -i64::try_from(self.edges.len() + 1).unwrap();
        let mut edge = json!({
            "id": id, "originalId": 0, "from": from, "to": to, "points": [],
            "minWidth": 0, "minHeight": 0, "labelPercentage": 0, "style": {},
            "sourceArrowhead": "", "targetArrowhead": if triangle { "triangle" } else { "" },
        });
        if let Some(width) = label {
            edge["label"] = json!({"Text": "l", "Position": "", "Width": width, "Height": 10});
        }
        self.edges.push(edge);
    }
}

fn random_place_graph(seed: i64) -> String {
    let mut rng = GoRand::new(seed);
    let mut graph = Fixture::default();
    let top = 3 + rng.int31n(9);
    for _ in 0..top {
        let parent = graph.add(0, 20 + 10 * rng.int31n(12), 20 + 10 * rng.int31n(8));
        if rng.int31n(5) == 0 {
            let mut child = 0;
            while child < 1 + rng.int31n(4) {
                graph.add(parent, 20 + 10 * rng.int31n(6), 20 + 10 * rng.int31n(5));
                child += 1;
            }
        }
    }
    if rng.int31n(2) == 0 {
        let hub = graph.add(0, 60, 40);
        let mut spoke = 0;
        while spoke < 4 + rng.int31n(5) {
            let leaf = graph.add(0, 30, 30);
            graph.connect(hub, leaf, false, None);
            spoke += 1;
        }
    }
    let count = graph.nodes.len();
    let mut edge = 0;
    while edge < count + rng.int31n(count) {
        edge += 1;
        let from = 1 + rng.int31n(count);
        let to = 1 + rng.int31n(count);
        if from == to || graph.parents[from - 1] == to || graph.parents[to - 1] == from {
            continue;
        }
        let triangle = rng.int31n(2) == 0;
        let label = (rng.int31n(4) == 0).then(|| 10 + rng.int31n(30));
        graph.connect(from, to, triangle, label);
    }
    json!({
        "nodes": graph.nodes, "edges": graph.edges, "containers": graph.containers,
        "CellSize": 0, "crossingCost": 0, "turnCost": 0, "nonCenterPortCost": 0,
    })
    .to_string()
}
