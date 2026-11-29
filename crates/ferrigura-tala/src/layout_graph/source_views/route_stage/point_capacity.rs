// SPDX-License-Identifier: BSD-3-Clause
// Copyright 2009 The Go Authors. All rights reserved.
//
// Adapted from Go 1.27.4 src/runtime/{slice,msize}.go and
// src/internal/runtime/gc/{malloc,sizeclasses}.go. See LICENSE-GO.

const POINTER_SIZE: usize = 8;
const THRESHOLD: usize = 256;
const PAGE_SIZE: usize = 8 * 1024;
const HEADER: usize = 8;
const MIN_HEADER_BODY: usize = 512;
const SIZE_CLASSES: [usize; 68] = [
    0, 8, 16, 24, 32, 48, 64, 80, 96, 112, 128, 144, 160, 176, 192, 208, 224, 240, 256, 288, 320,
    352, 384, 416, 448, 480, 512, 576, 640, 704, 768, 896, 1024, 1152, 1280, 1408, 1536, 1792,
    2048, 2304, 2688, 3072, 3200, 3456, 4096, 4864, 5376, 6144, 6528, 6784, 6912, 8192, 9472, 9728,
    10240, 10880, 12288, 13568, 14336, 16384, 18432, 19072, 20480, 21760, 24576, 27264, 28672,
    32768,
];

/// Capacity recorded by Go for append to a scanned `[]*geo.Point` on its
/// supported 64-bit targets. Source work counts capacity as well as length.
pub(crate) fn go_grow_route_points(old_capacity: usize, new_length: usize) -> usize {
    if new_length <= old_capacity {
        return old_capacity;
    }
    let double = old_capacity.saturating_mul(2);
    let mut next = old_capacity;
    if new_length > double {
        next = new_length;
    } else if old_capacity < THRESHOLD {
        next = double;
    } else {
        while next < new_length {
            let increment = next.saturating_add(3 * THRESHOLD) >> 2;
            next = next.saturating_add(increment);
        }
    }

    rounded_capacity(next)
}

fn rounded_capacity(length: usize) -> usize {
    let bytes = length.saturating_mul(POINTER_SIZE);
    let largest_class = SIZE_CLASSES[SIZE_CLASSES.len() - 1];
    let bytes = if bytes <= largest_class - HEADER {
        let header = if bytes > MIN_HEADER_BODY { HEADER } else { 0 };
        let class = SIZE_CLASSES.partition_point(|&size| size < bytes + header);
        SIZE_CLASSES[class] - header
    } else {
        bytes.saturating_add(PAGE_SIZE - 1) & !(PAGE_SIZE - 1)
    };
    bytes / POINTER_SIZE
}

/// Capacity after appending one point at a time to a route with an initial
/// literal or an explicitly created backing. Pass the number of stack
/// slots supplied by the pinned compiler's growsliceBuf call, or zero when
/// the source site uses ordinary growslice.
pub(crate) fn go_single_push_route_capacity(
    initial: usize,
    length: usize,
    stack_slots: usize,
) -> usize {
    let mut capacity = initial;
    while capacity < length {
        let next_length = capacity + 1;
        capacity = if next_length <= stack_slots {
            rounded_capacity(next_length)
        } else {
            go_grow_route_points(capacity, next_length)
        };
    }
    capacity
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_scanned_point_slice_capacity_matches_pinned_go() {
        let fixture: Vec<[usize; 4]> =
            serde_json::from_str(include_str!("testdata/point-capacity-go-1.27.4.json")).unwrap();
        for [old, next_length, burst, single] in fixture {
            assert_eq!(
                go_grow_route_points(old, next_length),
                burst,
                "{old} to {next_length}"
            );
            assert_eq!(
                go_single_push_route_capacity(old, next_length, 0),
                single,
                "{old} to {next_length}"
            );
        }
    }
    #[test]
    fn source_point_slice_capacity_with_compiler_buffer_matches_pinned_go() {
        let fixture: Vec<[usize; 2]> = serde_json::from_str(include_str!(
            "testdata/point-capacity-buffered-go-1.27.4.json",
        ))
        .unwrap();
        for [length, capacity] in fixture {
            assert_eq!(
                go_single_push_route_capacity(1, length, 4),
                capacity,
                "{length}"
            );
        }
    }
}
