// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_search3_test.go.

use std::collections::HashMap;

use serde::Deserialize;

use super::{matrix::*, *};

#[derive(Deserialize)]
struct Trial {
    trial: i64,
    graph: String,
    nodes: Vec<SourceNode>,
    events: Vec<Event>,
}

#[derive(Deserialize)]
struct Event {
    input: Input,
    expected: Receipt,
}

#[derive(Deserialize)]
struct Input {
    node: i64,
    #[serde(flatten)]
    operation: Operation,
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase")]
enum Operation {
    Move {
        #[serde(rename = "mustImprove")]
        must_improve: bool,
        points: Vec<[String; 2]>,
    },
    Swap {
        other: Option<i64>,
        #[serde(default)]
        points: Vec<[String; 2]>,
    },
    Transpose,
    Herds,
    Hub {
        spokes: Vec<i64>,
    },
    Stage {
        external: Option<[String; 2]>,
    },
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct Receipt {
    error: bool,
    state: Vec<[String; 2]>,
    herds: Vec<String>,
    work: u64,
    transaction: i64,
    memo: [u64; 3],
    version: u64,
    clock: u64,
}

#[test]
fn source_score_memo_bookkeeping_replays_original_operations() {
    let fixtures = std::env::var_os("TALA_SCORE_BOOKKEEPING").map_or_else(
        || include_str!("fixtures/score-bookkeeping.json").to_owned(),
        |path| std::fs::read_to_string(path).unwrap(),
    );
    let trials: Vec<Trial> = serde_json::from_str(&fixtures).unwrap();
    assert!(!trials.is_empty());
    let mut operations = 0;
    let mut differences = 0;
    let mut witnesses = [0; 3];
    for trial in &trials {
        operations += trial.events.len();
        let (failures, memo) = replay(trial);
        differences += failures;
        for (total, count) in witnesses.iter_mut().zip(memo) {
            *total += count;
        }
    }
    assert_eq!(differences, 0, "original operation receipts must match");
    assert!(witnesses.into_iter().all(|count| count > 0));
    println!(
        "{} trials and {operations} original optimizer operations",
        trials.len()
    );
}

fn replay(trial: &Trial) -> (usize, [u64; 3]) {
    let (mut arena, slots) = load_source_fixture(&trial.graph, &trial.nodes).unwrap();
    let view = arena.root();
    let fixed_origin = arena
        .prepare_sized_optimizer(view, None, &[], 0, Cancellation::None)
        .unwrap();
    let mut optimizer = SourceSizedOptimizer::new(view, fixed_origin, true).observe_quiet(true);
    optimizer.scores.observation = Some(Default::default());
    let active = || None;
    let cancellation = Cancellation::Signal(&active);
    let mut work =
        OptimizationWorkGuard::new(cancellation, "LocalOptimize", MAX_OPTIMIZATION_WORK_UNITS)
            .unwrap();
    let mut transactions =
        WorkGuard::new(cancellation, "LocalOptimizeTransactions", 1_000_000_000).unwrap();
    optimizer.snapshot.capture(&arena, view, &mut work).unwrap();
    optimizer.spatial.start_pass(cancellation);
    let mut rng = GoRand::new(trial.trial);
    let mut differences = 0;
    for (ordinal, event) in trial.events.iter().enumerate() {
        optimizer.spatial.rebuild(&arena, view, &mut work).unwrap();
        let mut replay = Bookkeeping {
            optimizer: &mut optimizer,
            arena: &mut arena,
            slots: &slots,
            work: &mut work,
            transactions: &mut transactions,
            rng: &mut rng,
            options: SizedPassOptions {
                cache_checked_positions: false,
                temperature: 1.0,
                abductions: None,
                obstacles: &[],
                cancellation,
            },
        };
        let result = replay.operation(&event.input);
        if result.is_err() {
            replay.optimizer.invalidate();
        }
        let actual = replay.receipt(result.is_err());
        if actual != event.expected {
            differences += 1;
            if differences == 1 {
                let expected = &event.expected;
                eprintln!(
                    "trial {} op {ordinal} node {}, actual {actual:?}, expected {expected:?}, error {result:?}",
                    trial.trial, event.input.node
                );
            }
        }
    }
    assert_eq!(optimizer.memo_verification().mismatches, 0);
    optimizer.snapshot.release();
    let memo = optimizer.scores.observation.unwrap();
    (differences, [memo.lookups, memo.hits, memo.lower_bounds])
}

struct Bookkeeping<'a, 'c> {
    optimizer: &'a mut SourceSizedOptimizer,
    arena: &'a mut GraphArena,
    slots: &'a HashMap<i64, usize>,
    work: &'a mut OptimizationWorkGuard<'c>,
    transactions: &'a mut WorkGuard<'c>,
    rng: &'a mut GoRand,
    options: SizedPassOptions<'c>,
}

impl Bookkeeping<'_, '_> {
    fn operation(&mut self, event: &Input) -> Result<(), GuardedOptimizerError> {
        let node = self.slots[&event.node];
        match &event.operation {
            Operation::Move {
                must_improve,
                points,
            } => {
                let outcome = self.move_node(node, *must_improve, points)?;
                if !outcome.moved {
                    self.optimizer.swap.best_candidate(
                        self.arena,
                        &mut self.optimizer.spatial,
                        SizedSwapRequest {
                            view: self.optimizer.view,
                            node,
                            abductions: None,
                            current: outcome.current_score,
                        },
                        self.rng,
                        SizedScoring {
                            cancellation: self.options.cancellation,
                            memo: Some(&mut self.optimizer.scores),
                        },
                        self.work,
                    )?;
                }
            }
            Operation::Swap { other, points } => {
                if let Some(other) = other {
                    self.optimizer
                        .commit_swap(self.arena, [node, self.slots[other]], self.work)?;
                    self.optimizer
                        .spatial
                        .rebuild(self.arena, self.optimizer.view, self.work)?;
                    self.move_node(node, true, points)?;
                }
            }
            Operation::Transpose => {
                self.optimizer.transpose_tracked(
                    self.arena,
                    node,
                    self.options,
                    self.transactions,
                )?;
            }
            Operation::Herds => {
                let first = self.arena.view(self.optimizer.view).nodes[0];
                let cell = self.arena.view(self.optimizer.view).cell_size;
                let point = self.arena.node_state[first].top_left.as_mut().unwrap();
                point.x -= cell;
                self.optimizer.scores.moved(first);
                self.optimizer.sync_herds(self.arena, self.work)?;
            }
            Operation::Hub { spokes } => {
                let spokes = spokes.iter().map(|id| self.slots[id]).collect::<Vec<_>>();
                self.optimizer.research_hub(
                    self.arena,
                    SizedMedianRequest {
                        view: self.optimizer.view,
                        node,
                        abductions: &[],
                        temperature: self.options.temperature,
                    },
                    self.options,
                    &spokes,
                    self.rng,
                    self.work,
                )?;
            }
            Operation::Stage { external } => {
                self.optimizer.begin_external_changes(self.arena);
                if let Some(point) = external {
                    let state = &mut self.arena.node_state[node];
                    state.top_left = Some(decode(point));
                    state.position_identity = state.position_identity.wrapping_add(1);
                }
                self.optimizer.end_external_changes(self.arena);
            }
        }
        Ok(())
    }

    fn move_node(
        &mut self,
        node: usize,
        must_improve: bool,
        points: &[[String; 2]],
    ) -> Result<SizedMoveOutcome, GuardedOptimizerError> {
        let points = points.iter().map(decode).collect::<Vec<_>>();
        let outcome = self.optimizer.movement.move_best(
            self.arena,
            &mut self.optimizer.spatial,
            SizedMoveRequest {
                view: self.optimizer.view,
                node,
                abductions: None,
                obstacles: &[],
                fixed_origin: self.optimizer.fixed_origin,
                must_improve,
            },
            &points,
            SizedScoring {
                cancellation: self.options.cancellation,
                memo: Some(&mut self.optimizer.scores),
            },
            self.work,
        )?;
        self.optimizer.record_move(node, &outcome);
        Ok(outcome)
    }

    fn receipt(&self, error: bool) -> Receipt {
        let slots = &self.arena.view(self.optimizer.view).nodes;
        let state = slots
            .iter()
            .map(|&slot| {
                let point = self.arena.node_state[slot].top_left.unwrap();
                [point.x, point.y].map(encode)
            })
            .collect();
        let herds = slots
            .iter()
            .filter_map(|&slot| {
                self.arena
                    .herd_assignment(slot)
                    .map(|herd| encode(herd.value))
            })
            .collect();
        let memo = self.optimizer.scores.observation.unwrap();
        Receipt {
            error,
            state,
            herds,
            work: self.work.used(),
            transaction: self.transactions.used(),
            memo: [memo.lookups, memo.hits, memo.lower_bounds],
            version: self.optimizer.scores.version,
            clock: self.optimizer.scores.clock,
        }
    }
}

fn encode(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

fn decode(value: &[String; 2]) -> Point {
    let coordinate = |bits| f64::from_bits(u64::from_str_radix(bits, 16).unwrap());
    Point {
        x: coordinate(&value[0]),
        y: coordinate(&value[1]),
    }
}
