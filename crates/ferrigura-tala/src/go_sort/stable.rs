// SPDX-License-Identifier: BSD-3-Clause
// Copyright 2022 The Go Authors. All rights reserved.
// Adapted from Go 1.27.4 src/slices/zsortanyfunc.go. See LICENSE-GO.

/// Go's stable insertion/SymMerge order, including its comparison sequence.
/// Some source comparators equate unordered floats to otherwise ordered
/// values, so a different stable algorithm can select different edge order.
pub(crate) fn stable_sort_by<T>(values: &mut [T], less: impl Fn(&T, &T) -> bool) {
    const BLOCK: usize = 20;
    for block in values.chunks_mut(BLOCK) {
        for index in 1..block.len() {
            let mut at = index;
            while at > 0 && less(&block[at], &block[at - 1]) {
                block.swap(at, at - 1);
                at -= 1;
            }
        }
    }

    let mut width = BLOCK;
    while width < values.len() {
        for chunk in values.chunks_mut(2 * width) {
            if width < chunk.len() {
                symmetric_merge(chunk, 0, width, chunk.len(), &less);
            }
        }
        width *= 2;
    }
}

fn symmetric_merge<T>(
    values: &mut [T],
    first: usize,
    middle: usize,
    last: usize,
    less: &impl Fn(&T, &T) -> bool,
) {
    if middle - first == 1 {
        let insertion = lower_bound(middle, last, |at| less(&values[at], &values[first]));
        values[first..insertion].rotate_left(1);
        return;
    }
    if last - middle == 1 {
        let insertion = lower_bound(first, middle, |at| !less(&values[middle], &values[at]));
        values[insertion..last].rotate_right(1);
        return;
    }

    let center = first.midpoint(last);
    let split_sum = center + middle;
    let (left, right) = if middle > center {
        (split_sum - last, center)
    } else {
        (first, middle)
    };
    let start = lower_bound(left, right, |at| {
        !less(&values[split_sum - 1 - at], &values[at])
    });
    let end = split_sum - start;
    if start < middle && middle < end {
        values[start..end].rotate_left(middle - start);
    }
    if first < start && start < center {
        symmetric_merge(values, first, start, center, less);
    }
    if center < end && end < last {
        symmetric_merge(values, center, end, last, less);
    }
}

fn lower_bound(mut start: usize, mut end: usize, before: impl Fn(usize) -> bool) -> usize {
    while start < end {
        let middle = start.midpoint(end);
        if before(middle) {
            start = middle + 1;
        } else {
            end = middle;
        }
    }
    start
}
