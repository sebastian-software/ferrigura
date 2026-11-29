// SPDX-License-Identifier: MPL-2.0
// Source case: D2 b463ea5, internal/placement/optimizer_search3_test.go.

use super::*;
use crate::layout_graph::source_views::scoring::SourceEdgeLengthOptions;

#[test]
fn source_counted_move_records_full_edge_length_and_auxiliary_scores() {
    let signal = || None;
    let trace = std::env::var_os("TALA_SOURCE_MOVE_SCORE_TRACE").is_some();
    let mut fingerprint = 0xcbf2_9ce4_8422_2325u64;
    let mut checked = 0;
    let mut checked_all = 0;
    for cancellation in [Cancellation::Signal(&signal), Cancellation::None] {
        let signaled = matches!(cancellation, Cancellation::Signal(_));
        for trial in 0..800_i64 {
            let mut input = fixture(9000 + trial);
            let mut index = input.index_with_cancellation(cancellation);
            let mut work = OptimizationWorkGuard::new(
                cancellation,
                "LocalOptimize",
                MAX_OPTIMIZATION_WORK_UNITS,
            )
            .unwrap();
            let outcome =
                input.move_best_with_cancellation(&mut index, true, cancellation, &mut work);
            let mut level = 0;
            let mut bits = String::new();
            let status = match outcome {
                Err(_) => "error",
                Ok(outcome) if outcome.moved => "moved",
                Ok(outcome) => {
                    let position = input.graph.node_state[input.node].top_left;
                    (level, bits) = score_receipt(outcome.current_score, position);
                    if level > 0 {
                        let score = outcome.current_score.unwrap();
                        let fresh = input
                            .graph
                            .source_node_edge_length(
                                input.node,
                                SourceEdgeLengthOptions::POSITIONED,
                                Cancellation::None,
                            )
                            .unwrap();
                        assert_eq!(
                            score.edge_length.to_bits(),
                            fresh.to_bits(),
                            "trial {trial}"
                        );
                        checked += 1;
                        if let Some([columns, symmetry]) = score.full {
                            let fresh_columns = input
                                .graph
                                .source_column_crossing_cost(input.node, None, Cancellation::None)
                                .unwrap();
                            let fresh_symmetry = input
                                .graph
                                .source_node_symmetry(input.node, None, Cancellation::None)
                                .unwrap();
                            assert_eq!(columns.to_bits(), fresh_columns.to_bits(), "trial {trial}");
                            assert_eq!(
                                symmetry.to_bits(),
                                fresh_symmetry.to_bits(),
                                "trial {trial}"
                            );
                            checked_all += 1;
                        }
                    }
                    "stayed"
                }
            };
            let row = serde_json::json!([signaled, trial, status, level, bits]).to_string();
            for byte in row.bytes().chain(*b"\n") {
                fingerprint = (fingerprint ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
            if trace {
                println!("TALA_SOURCE_MOVE_SCORE_RECORD {row}");
            }
        }
    }
    assert_eq!([checked, checked_all], [1066, 1066]);
    if cfg!(target_arch = "aarch64") {
        assert_eq!(fingerprint, 0xb393_a0c7_3874_34f5);
    } else if cfg!(target_arch = "x86_64") {
        assert_eq!(fingerprint, 0x68af_f4d1_d779_2f0b);
    }
}
