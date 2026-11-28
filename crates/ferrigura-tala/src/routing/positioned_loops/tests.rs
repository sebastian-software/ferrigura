// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/loops/loops_test.go.

use super::*;

#[test]
fn loop_order_keeps_equal_caption_areas_in_their_source_order() {
    let input = [
        entry(0, [10.0, 10.0]),
        entry(1, [20.0, 10.0]),
        entry(2, [20.0, 5.0]),
        entry(3, [5.0, 10.0]),
    ];
    let original = input;
    assert_eq!(indices(&input), [3, 0, 2, 1]);
    assert_eq!(input, original);
}

#[test]
fn loop_order_preserves_the_order_of_opposite_one_sided_arrows() {
    let mut input = [entry(0, [0.0; 2]), entry(1, [0.0; 2]), entry(2, [0.0; 2])];
    input[0].arrows = [false, true];
    input[2].arrows = [true, false];
    assert_eq!(indices(&input), [0, 2, 1]);
}

#[test]
fn loop_order_treats_nan_caption_area_as_an_unchanged_tie() {
    let input = [entry(0, [f64::NAN, 10.0]), entry(1, [10.0, 10.0])];
    assert_eq!(indices(&input), [0, 1]);
}

fn entry(index: usize, label_dimensions: [f64; 2]) -> LoopOrderEntry {
    LoopOrderEntry {
        index,
        arrows: [false; 2],
        label_dimensions,
    }
}

fn indices(input: &[LoopOrderEntry]) -> Vec<usize> {
    order_loop_edges(input.iter().copied())
        .into_iter()
        .map(|entry| entry.index)
        .collect()
}
