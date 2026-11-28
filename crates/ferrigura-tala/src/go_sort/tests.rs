// SPDX-License-Identifier: BSD-3-Clause

use super::sort;

fn key(mut index: usize, size: usize, pattern: usize) -> usize {
    match pattern {
        0 => 0,
        1 => index / 7,
        2 => size - index,
        3 => (size - index) / 3,
        4 => {
            if index == size / 7 || index == size / 3 {
                index = size / 7 + size / 3 - index;
            }
            index / 3
        }
        5 => index.min(size - 1 - index),
        6 => index % 19,
        _ => {
            let bits = (index + size) as u64;
            let bits = (bits ^ (bits >> 16)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let modulo = if pattern == 7 { 17 } else { 104_729 };
            ((bits ^ (bits >> 35)) % modulo) as usize
        }
    }
}

#[test]
fn route_sort_matches_go_equal_coordinate_permutations() {
    let sizes = [
        0, 1, 2, 12, 13, 31, 32, 48, 49, 50, 51, 63, 64, 65, 100, 127, 128, 129, 256, 257, 1024,
        8192, 50_000,
    ];
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    for size in sizes {
        for pattern in 0..9 {
            let mut entries: Vec<_> = (0..size).collect();
            let key = |index| key(index, size, pattern);
            sort(&mut entries, |left, right| key(left) < key(right));
            assert!(entries.windows(2).all(|pair| key(pair[0]) <= key(pair[1])));
            for entry in entries {
                digest = (digest ^ entry as u64).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    // Regenerate with tools/tala-pilot/replay-route-sort.go.txt and the pinned Go toolchain.
    println!("TALA route sort {digest:016x}");
    assert_eq!(digest, 0x4f17_b250_643f_2dcb);
}
