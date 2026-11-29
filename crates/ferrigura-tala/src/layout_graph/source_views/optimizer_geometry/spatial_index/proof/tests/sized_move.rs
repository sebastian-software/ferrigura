// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_unoccupied_test.go.

use super::*;
use crate::{
    geometry::Box as Obstacle,
    layout_graph::source_views::optimizer_geometry::sized_move::{
        CurrentSizedScore, SizedMoveOutcome, SizedMoveRequest, SizedMoveScratch,
    },
    limits::MAX_OPTIMIZATION_WORK_UNITS,
};

mod descendants;
mod no_search;
mod sized_swap;

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct MoveReceipt {
    trial: usize,
    counted: bool,
    search_status: String,
    search_distance: i32,
    search_work: u64,
    status: String,
    work: u64,
    moved: bool,
    exact: bool,
    score_level: u8,
    score_bits: String,
    positions: Vec<String>,
}

#[test]
fn source_move_node_to_best_matches_pinned_stepped() {
    let trace = std::env::var_os("TALA_SOURCE_MOVE_TRACE").is_some();
    let mut rows = include_str!("sized-move-receipts.jsonl").lines();
    let mut mismatches = Vec::new();
    let mut results = [0; 3];
    for trial in 0..600 {
        let counted = MoveFixture::new(trial).run(trial, true);
        let stepped = MoveFixture::new(trial).run(trial, false);
        assert_eq!(
            counted.search_status, stepped.search_status,
            "trial {trial}: search status"
        );
        assert_eq!(
            counted.search_distance, stepped.search_distance,
            "trial {trial}: search distance"
        );
        assert_eq!(
            counted.search_work, stepped.search_work,
            "trial {trial}: search work"
        );
        assert_eq!(
            counted.status, stepped.status,
            "trial {trial}: final status"
        );
        assert_eq!(counted.work, stepped.work, "trial {trial}: total work");
        assert_eq!(counted.moved, stepped.moved, "trial {trial}: moved");
        assert_eq!(
            counted.exact, stepped.exact,
            "trial {trial}: coordinate changes"
        );
        assert_eq!(
            counted.positions, stepped.positions,
            "trial {trial}: placed coordinates"
        );
        results[if counted.status != "ok" {
            0
        } else if counted.moved {
            1
        } else {
            2
        }] += 1;
        for actual in [counted, stepped] {
            if trace {
                println!(
                    "TALA_SOURCE_SIZED_MOVE {}",
                    serde_json::to_string(&actual).unwrap()
                );
            }
            let expected: MoveReceipt = serde_json::from_str(rows.next().unwrap()).unwrap();
            if actual != expected {
                mismatches.push((actual, expected));
            }
        }
    }
    assert!(rows.next().is_none());
    assert!(results.iter().all(|&count| count > 0));
    assert!(
        mismatches.is_empty(),
        "{} receipt differences; first:
{:#?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(3)]
    );
}

struct MoveFixture {
    graph: GraphArena,
    node: usize,
    original: Point,
    floor: Option<Point>,
    obstacles: Vec<Obstacle>,
    candidates: Vec<Point>,
    limit: u64,
    after_search: bool,
    median: f64,
    must_improve: bool,
}

impl MoveFixture {
    fn new(trial: usize) -> Self {
        let mut rng = GoRand::new((1000 + trial) as i64);
        let (graph, node, original, cell) = positioned_fixture(&mut rng, 14);
        let floor = (rng.int31n(4) == 0).then(|| random_point(&mut rng, 30, 10.0, -200.0));
        let mut obstacles = Vec::new();
        if rng.int31n(3) == 0 {
            let origin = random_point(&mut rng, 40, 10.0, -100.0);
            obstacles.push(Obstacle {
                x: origin.x,
                y: origin.y,
                width: 80.0,
                height: 60.0,
            });
        }

        let coordinate =
            |value: f64, offset: i32| ((value + f64::from(offset) * cell) / cell).round() * cell;
        let mut candidates = Vec::new();
        let mut k = 0;
        while k < 5 + rng.int31n(60) {
            candidates.push(Point {
                x: coordinate(original.x, rng.int31n(40) as i32 - 20),
                y: coordinate(original.y, rng.int31n(40) as i32 - 20),
            });
            if rng.int31n(10) == 0 {
                candidates.push(original);
            }
            if rng.int31n(10) == 0 && candidates.len() > 1 {
                candidates.push(candidates[rng.int31n(candidates.len() - 1)]);
            }
            k += 1;
        }
        let limit = match rng.int31n(3) {
            0 => rng.int31n(4000) as u64,
            1 => rng.int31n(40_000) as u64,
            _ => u64::MAX,
        };
        let after_search = rng.int31n(2) == 0;
        let median = coordinate(original.x, rng.int31n(10) as i32 - 5);
        let must_improve = rng.int31n(2) == 0;
        Self {
            graph,
            node,
            original,
            floor,
            obstacles,
            candidates,
            limit,
            after_search,
            median,
            must_improve,
        }
    }

    fn run(mut self, trial: usize, counted: bool) -> MoveReceipt {
        let mut index = self.index();
        let mut work = work(self.limit);
        let before = positions(&self.graph);
        let search = self
            .after_search
            .then(|| self.search(&mut index, counted, &mut work));
        let (search_status, distance) = match search {
            None => ("skipped", 0),
            Some(Ok(distance)) => ("ok", distance),
            Some(Err(ref error)) => (status_of(error, true), 0),
        };
        let search_work = work.used();
        let (status, moved, exact, score) = match search {
            Some(Err(_)) => (search_status, false, false, None),
            Some(Ok(_)) | None => match self.move_best(&mut index, counted, &mut work) {
                Ok(SizedMoveOutcome {
                    moved,
                    exact,
                    current_score,
                }) => ("ok", moved, exact, current_score),
                Err(ref error) => (status_of(error, false), false, false, None),
            },
        };
        let after = positions(&self.graph);
        if status != "ok" {
            assert_eq!(after, before, "trial {trial}: rollback {status}");
        }
        let (score_level, score_bits) =
            score_receipt(score, self.graph.node_state[self.node].top_left);
        MoveReceipt {
            trial,
            counted,
            search_status: search_status.to_owned(),
            search_distance: distance,
            search_work,
            status: status.to_owned(),
            work: work.used(),
            moved,
            exact,
            score_level,
            score_bits,
            positions: after,
        }
    }

    fn index(&self) -> OptimizerSpatialIndex {
        self.index_with_cancellation(Cancellation::None)
    }

    fn index_with_cancellation(&self, cancellation: Cancellation<'_>) -> OptimizerSpatialIndex {
        let mut index = OptimizerSpatialIndex::default();
        index.start_pass(cancellation);
        let mut work =
            OptimizationWorkGuard::new(cancellation, "LocalOptimize", MAX_OPTIMIZATION_WORK_UNITS)
                .unwrap();
        index
            .rebuild(&self.graph, self.graph.root(), &mut work)
            .unwrap();
        index
    }

    fn move_best(
        &mut self,
        index: &mut OptimizerSpatialIndex,
        counted: bool,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<SizedMoveOutcome, Error> {
        self.move_best_with_cancellation(index, counted, Cancellation::None, work)
    }

    fn move_best_with_cancellation(
        &mut self,
        index: &mut OptimizerSpatialIndex,
        counted: bool,
        cancellation: Cancellation<'_>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<SizedMoveOutcome, Error> {
        let mut movement = SizedMoveScratch::default();
        movement.force_stepped = !counted;
        let view = self.graph.root();
        movement
            .move_best(
                &mut self.graph,
                index,
                SizedMoveRequest {
                    view,
                    node: self.node,
                    abductions: None,
                    obstacles: &self.obstacles,
                    fixed_origin: self.floor,
                    must_improve: self.must_improve,
                },
                &self.candidates,
                cancellation.into(),
                work,
            )
            .map_err(GuardedOptimizerError::into_layout_error)
    }

    fn search(
        &self,
        index: &mut OptimizerSpatialIndex,
        counted: bool,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<i32, Error> {
        let request = NearestPlacement {
            view: self.graph.root(),
            node: self.node,
            median: Point {
                x: self.median,
                y: self.original.y,
            },
            fixed_origin: self.floor,
            minimize_self: true,
        };
        if counted {
            index
                .closest_unoccupied(&self.graph, request, None, work)
                .map_err(GuardedOptimizerError::into_layout_error)
        } else {
            index
                .walk_nearest(&self.graph, request, None, work, false)
                .map_err(GuardedOptimizerError::into_layout_error)?
                .ok_or(Error::UnsupportedGraph)
        }
    }
}

fn positioned_fixture(rng: &mut GoRand, maximum: usize) -> (GraphArena, usize, Point, f64) {
    let cell = [5.0, 10.0, 20.0][rng.int31n(3)];
    let len = 2 + rng.int31n(maximum);
    let mut graph = spacing_graph(rng, len, cell);
    for state in &mut graph.node_state {
        state
            .top_left
            .get_or_insert_with(|| random_point(rng, 50, 10.0, -150.0));
    }
    let node = rng.int31n(len);
    let original = graph.node_state[node].top_left.unwrap();
    (graph, node, original, cell)
}

fn status_of(error: &Error, search: bool) -> &'static str {
    match (error, search) {
        (Error::WorkLimit, true) => "search-budget",
        (Error::WorkLimit, false) => "move-budget",
        (Error::UnsupportedGraph, true) => "search-unoccupied",
        (Error::UnsupportedGraph, false) => "move-no-placement",
        (_, _) => panic!("unexpected optimizer error: {error}"),
    }
}

fn positions(graph: &GraphArena) -> Vec<String> {
    graph
        .node_state
        .iter()
        .map(|state| {
            state.top_left.map_or_else(
                || "-".to_owned(),
                |point| format!("{:016x}/{:016x}", point.x.to_bits(), point.y.to_bits()),
            )
        })
        .collect()
}

fn score_receipt(score: Option<CurrentSizedScore>, position: Option<Point>) -> (u8, String) {
    let Some(score) = score.filter(|score| {
        position.is_some_and(|p| {
            p.x.to_bits() == score.location.x.to_bits()
                && p.y.to_bits() == score.location.y.to_bits()
        })
    }) else {
        return (0, String::new());
    };
    let edge = score.edge_length.to_bits();
    match score.full {
        Some([crossing, symmetry]) => (
            2,
            format!(
                "{edge:016x}/{:016x}/{:016x}",
                crossing.to_bits(),
                symmetry.to_bits()
            ),
        ),
        None => (1, format!("{edge:016x}")),
    }
}
